# ClickHouse, read-only

Tabletist opens a ClickHouse database as a fourth engine: browse, count,
filter, read the structure and the DDL, run reads in the SQL editor, and
let agents read it through the MCP server. Nothing writes in this spec.

It builds on the research and the HTTP spike of pull request 246:
`2026-10-30-clickhouse-connection-research.md` and
`crates/tabletist-db/src/clickhouse.rs`.

## Current state (2027-01-01)

The transport, connections and the desktop are built. A person can save, test
and open a ClickHouse connection in the app, whose window lists its databases
and objects, shows a table's rows, structure and DDL, and runs scripts that
read in the SQL editor. With no tab open it says the server's version, time
zone and encryption. Nothing in it writes.
The command line can read a connection through the app or its background
service after explicit approval. MCP and standalone profiles exclude it.
What was decided on the way is in
`../plans/2026-12-28-clickhouse-connections.md`. The rest of this file is the
design as written on 2026-10-31. Where it, the research or the transport
plan differs from this section, this section holds.

### Phases

The work is now Phase 5.2 of the program access series. "Phase 1" to
"phase 5" elsewhere in these files are the numbers of 2026-10-31.

| Now | What | Then |
| --- | --- | --- |
| 5.2.1 | The transport (built) | 1 |
| 5.2.2 | Registration (`Driver`, `Dialect`) and connections (built) | 2, 3 |
| 5.2.3 | The catalog, in the desktop (built) | 2, 3 |
| 5.2.4 | SQL and grids, in the desktop (built) | 2, 3 |
| 5.2.5 | Access from the command line through `tabletist-access` (built) | 4 |
| 5.2.6 | Standalone mode | none |

The command line checks a single read or EXPLAIN twice and binds typed
parameters in the request body. The driver checks tables and computed
expressions before executing. Views, external engines and guarded connections
are refused. The server must be trusted to enforce grants and row policies.
A catalog check before and after execution cannot prevent concurrent DDL.

For 5.2.6, keep standalone profiles closed until the runtime has explicit
profile, trust, credential, policy and audit rules for ClickHouse. Reuse the
driver checks and limits. Test listing and direct requests before changing
`Transport::serves`. Keep MCP excluded.

MCP is deprecated and gains nothing here: what "Agents (MCP)" says of
checks, limits and refusals is for `tabletist-access`. The website's pages
come with what they describe, and name no phase and no pull request.

### The catalog as built

- `Structure::engine` holds the engine's name and what the user is not
  shown: the skipping indexes (refused with 497), or columns, where
  `CHECK GRANT SHOW COLUMNS` does not confirm the whole table.
- The primary key is an `IndexInfo` of its own (`PRIMARY KEY`) beside the
  sorting key (`ORDER BY`). `EPHEMERAL` is written before a default as
  `ALIAS` and `MATERIALIZED` are, and is not `generated`.
- `SHOW CREATE TABLE` answers for a dictionary too, and is the only
  statement sent for DDL.
- A list is whole or an error: the overflow modes are sent as `throw`, and
  `limit` and `offset` as 0. The user's own caps are left as they are.
- A name that is not UTF-8 is refused. Mended, it could name another table.
- An error is the app's own sentence and the server's code. The server's
  words can quote names and values.

### The desktop as built

- **Who may ask.** `Driver::sql_dialect()` is the window's question, and names
  ClickHouse. The command line uses `Driver::command_line_dialect()`.
  Ask and published queries use `Driver::program_dialect()`, which excludes it.
- **Rows.** A table opens on a page of them. Nothing is counted until the
  person asks. A condition typed as SQL is not taken
  (`Driver::takes_conditions`): it could call what reads a file or another
  server. The filter bar says so, and `/` opens it. A cell's value is offered
  as a filter where the server finds the row again by it: not an array, a map,
  a tuple, an aggregate state, a NaN, or a `FixedString` that ends in zeros.
- **Order.** Nothing of a table is unique, so a sort leaves rows that are equal
  in it anywhere. The page says "Order may change", sorted or not
  (`Driver::has_keys`), and no key is claimed.
- **Scripts.** The run switch is fixed on read-only, and the window promises no
  transaction, as there is none (`NoWrites::ReadOnlyEngine`). The checker runs
  with the script and not on the window's thread.
- **Exports** are of what is loaded: a table's page, the rows selected, a
  result (`Driver::streams`). The choices that would read more are greyed with
  the reason, and refused again below the window.
- **Left out:** Format (it could change what a statement means), Explain, Ask,
  saved queries, labels of foreign keys, lookups, edits and imports.
- **Unqualified names** are completed for the connection's database. Where it
  names none, the user's default is the server's to know, and none is assumed.

### Sending and stopping a statement

- **Sent once.** A kept connection seen closed before anything is written
  is dropped for a new one. After that nothing is sent again: a failed
  write or flush, a close with no answer or a cut answer is
  `ConnectionLost`, which does not say whether the statement ran. This
  replaces "replaced once" below and the plan's `RETRY_WINDOW`.
- **Stopped before the next.** A session takes its callers' statements one
  at a time. One dropped mid-run, whose connection is lost, or whose answer
  is not read to its end (a page that filled, `WITH TOTALS`' rows, an
  answer that makes no sense) keeps the session's turn while `KILL QUERY
  ... SYNC` for its `query_id` runs. The page itself comes back at once. An
  answer read to its end, rows or error, needs no kill. A statement counts
  as stopped when the kill's last row is whole, names that `query_id` and
  says `finished`. An answer without a row (25.8 sends no byte at all) is
  confirmed by a count of that `query_id` in `system.processes`, and only
  `0` is taken.
- **Else refused.** With no such proof within 5 seconds, kill and count
  together, the `query_id` stays: the next statement tries to stop it
  again, and fails rather than run beside it.
- **Bounds.** 64 KiB for an answer's head (any `1xx` before it counted)
  and for each answer to a kill or its count. 64 MiB for one row as sent,
  its newline included. A chunked body has a guard, not an exact line
  size: when its framing is incomplete and makes no progress with more
  than 64 KiB held, reading stops. Past any of these, the answer is a lost
  connection.

### Known limits

- Stopping is best effort and undoes nothing a statement did.
- One at a time is what the session sends, not a promise of what the server
  runs. A statement the server registers only after the kill and the count
  found nothing is not seen by them, and can run beside the next one until
  the server sees its connection closed and cancels it, for
  `cancel_http_readonly_queries_on_client_close`, sent with every statement.
- The kill and the count see what `system.processes` shows the session's
  user on the server that answers. A refused read leaves the statement
  unconfirmed. A row hidden without an error (a row policy), or a balancer
  that sends the kill to another replica, would count as `0`. So a
  connection is refused unless its user sees its own statement in
  `system.processes`, and where two connections held open together say two
  `serverUUID()`s. A count of `0` is taken only with the counting
  statement's own row and that same identity. One identity twice is no
  proof of a single server, and nothing says so to the person.
- A user whose profile sets `readonly`, 1 or 2, is refused: the server
  takes no setting from it, and no statement goes without `readonly=1`.
- One result holds at most 64 MiB here and a script's 256 MiB together, as
  errors and never as parts. Nothing caps what a statement takes on the
  server: its memory is the user's settings profile's to limit. Whether
  Tabletist should send a cap of its own is not decided.
- What a view or a table of an engine such as `URL` reads is not checked, and
  that a function is the server's own rests on `system.functions` as the user
  is shown it. A person connects to a server whose administrators they trust.
- Pages are `LIMIT` and `OFFSET` over an order that is not unique, so a row can
  show twice or not at all, and a late page costs the server the ones before.
- At trace, `ureq_proto` logs every byte sent and read, the password among
  them. The app turns those lines off, and where a `RUST_LOG` lets one
  through it is written without its contents. Any other program that uses
  the module must do the same.
- What the plan's last section left for "phase 2" is still open, but for
  what is said here.

### Before a statement of anyone's runs

The transport authorizes nothing: it sends the SQL it is given, which must
be a read we trust that names no `FORMAT`. It sends it under `readonly=1`
and says in the URL how a null, a boolean and a line's end are written. The
server then refuses a top-level `SETTINGS` that changes anything (code 164),
where under `readonly=2` one could change what the rows are read as. One in
a subquery still runs, and does not reach how the answer is written.

`readonly=1` is no fence either: `BACKUP` and `KILL` run, and the scalar
`file('…')` reads a server's file (the probe table below). The editor's
statements pass the checker below first, and 5.2.5 and 5.2.6 need the checks
and the policy of `tabletist-access` before they take one from a program.

The `readonly=2` that this design first gave the SQL editor is not built.

### Tests

CI runs the library's, the server's and the core's ClickHouse tests against the
compose server (25.8), over HTTP, HTTPS and an SSH tunnel, in the
integration job's ClickHouse step. It fails if a URL is missing. This
replaces what these files say of ClickHouse not being in CI. The window's
live tests (`src/ui/clickhouse_live_tests.rs`) run by hand. The Bookshop
fixture and the `agent` and `ddl` suites are not part of it yet.

## Decisions taken with the user

Asked and answered on 2026-10-31.

| Question | Decision |
| --- | --- |
| What a ClickHouse connection does first | Read-only everywhere, and agents read it too |
| Which URLs are read | `clickhouse://` with `sslmode` and `sslrootcert`, and `http://` and `https://` as ClickHouse Cloud shows them |
| What TLS `prefer` means without an in-protocol upgrade | Try a TLS handshake once at connect (no certificate check, as libpq's `prefer`); if the server does not speak TLS, plain HTTP for the session |
| Transport | Our own: tokio, tokio-rustls with `tls::client_config`, HTTP/1.1 by ureq-proto. Not the spike's ureq, not the official `clickhouse` crate |
| The SQL editor's fence | The server's `readonly=2` behind an allowlist of our own, so `SET` and `SETTINGS` work. Changed in 5.2.4: `readonly=1` and a checker, without either |

## What the server does under `readonly`

Probed on 25.8 (compose) on 2026-10-31. It is why the fence has the
shape below. "Runs" in a write's row means the write happened; the
probe's files and backups were removed after.

| Statement | `readonly=1` | `readonly=2` |
| --- | --- | --- |
| `INSERT INTO FUNCTION file(…)`, `url(…)` | refused | runs (wrote a file) |
| `EXPLAIN PIPELINE INSERT INTO FUNCTION file(…) …` | refused | runs (created the file) |
| `EXPLAIN SYNTAX INSERT INTO FUNCTION file(…) …` | not probed | no file |
| `BACKUP DATABASE … TO File(…)` | runs | runs |
| `KILL QUERY …` | runs | runs |
| `CREATE TEMPORARY TABLE` | refused | runs (session only) |
| `SET x = …`, top-level `SETTINGS x = …` | refused | runs, and lifts the URL's limits |
| `SETTINGS` in a subquery | runs | runs; the URL's `max_execution_time` and `max_result_rows` still hold |
| `SET readonly = 0`, `SETTINGS readonly = 0` | refused | refused |
| `SELECT … FROM url(…)`, `file(…)`, `fileCluster(…)` | refused | runs |
| `numbers()`, `generateRandom()`, `system.*`, `sleep()` | runs | runs |
| `SELECT file('…')`, the scalar function (a file in `user_files`) | runs | runs |
| `OPTIMIZE`, `SYSTEM …`, `CREATE TABLE` | refused | refused |
| `SELECT … INTO OUTFILE` (over HTTP) | refused | refused |
| Settings in the URL (`max_result_rows`, `query_id`, `param_*`) | accepted | accepted |

So no level is a fence alone: `BACKUP` and `KILL` pass both, and under
`readonly=2` `INSERT INTO FUNCTION` runs, wrapped in `EXPLAIN PIPELINE`
too. Each kind of request gets the strictest level that serves it, and
the editor and agents get an allowlist of our own in front:

| Request | Level | Our check |
| --- | --- | --- |
| Browsing: catalog, rows, counts, DDL, `raw_where` | `readonly=1` | SQL built by `dialect.rs`; `raw_where` refused (below) |
| SQL editor | `readonly=1` (5.2.4; first planned as 2) | the checker |
| Agents | `readonly=1` | the allowlist without `SET` and `USE`, `check_read`, `effects` |

## Architecture

All of it is in `crates/tabletist-db/src/clickhouse/`, beside `pg/` and
`mysql/`, and `crates/tabletist-db/src/clickhouse.rs`:

- `clickhouse/http.rs`, the transport. A tokio `TcpStream` to
  `spec.host:spec.port`, or to `127.0.0.1:via` through an SSH tunnel.
  With TLS, tokio-rustls wraps it with `tls::client_config(mode,
  ca_file)`, and the server name is always `spec.host`, so a tunnel
  checks the real host's certificate. HTTP/1.1 is ureq-proto's sans-IO
  `Call`, which ureq uses inside. Connections are kept alive in a pool
  of two: one runs statements, the other sends `KILL QUERY` while one
  runs.
- New direct dependencies of `tabletist-db`, each with its line in
  `Cargo.toml`: tokio-rustls (0.26, in the tree through
  tokio-postgres-rustls) and ureq-proto (0.6, in the tree through ureq,
  pinned to ureq's version and moved with it). The lockfile gains no
  crate.
- `prefer` is decided once, at connect: a TLS handshake that checks no
  certificate. A server that answers it with anything but TLS gets plain
  HTTP for the rest of the session, and `is_encrypted()` says which.
- `clickhouse/read.rs`, the spike's reader as it is (`read_tsv`, `value`,
  `kind`, `server_error`), on an async buffered reader.
- `clickhouse.rs`, the `Conn` that is the `Adapter`. One statement at a
  time, as on PostgreSQL and MySQL (the spike's lock), each with its own
  `query_id`. `CancelInner::ClickHouse` holds the transport and the
  running `query_id`.
- Removed: the spike's `ureq` code, and `ureq` from `tabletist-db`'s
  dependencies.

Every request is a POST of one statement. The user, password and
database go in the `X-ClickHouse-User`, `X-ClickHouse-Key` and
`X-ClickHouse-Database` headers, never in the URL. Bound values stay out
of the URL too: a filter's or an agent's value is user data, and proxies
and servers log request targets. A statement with bound values is sent
as a `multipart/form-data` body, a `query` part holding the statement and
a `param_p<n>` part for each value; one without them is the statement as
the body. Phase 2's server tests show 25.8 binding parts from the body
before anything relies on it. Phase 1 sends no `param_*`. Settings go in
the URL: `readonly` (per the table above), `query_id`, `session_id` for
a script, and for the editor and agents `max_execution_time`. Every
overflow mode is `throw`, `result_overflow_mode` with them: `break` would
also end a result at a cap of the user's profile (`max_result_bytes`) and
say nothing. So no `max_result_rows` is sent: the reader stops where the
page is full and the statement is killed there. Rows come back as
`TabSeparatedWithNamesAndTypes`, and one result holds at most 64 MiB in
memory: past it the result is an error, not a part of itself.

A user whose own profile is `readonly=1` already has `readonly=1` in
force, and is refused every setting. `connect` asks
`SELECT getSetting('readonly')`; for such a user the URL carries only
`query_id` and the format. Browsing is unchanged (its limits
are `LIMIT` in the SQL). The editor and agents get the row cap from the
reader (it stops at the cap, sends `KILL QUERY` for the statement and
drops the connection: a dropped connection does not stop a query, and
nothing on the server caps this user's rows) and the timeout from the
client (it cancels with `KILL QUERY`), and a script's `SET` fails with
the server's own error. The editor's reader stops at the cap the same
way for every user. `KILL QUERY` runs under every `readonly` level (the
table above).

## The engine in `tabletist-db`

### Identity and connecting

- `Driver::ClickHouse` (serde `clickhouse`, label "ClickHouse", default
  port 8123) and `Dialect::ClickHouse`. Every match on the two names it,
  as AGENTS.md asks.
- New: `Driver::tls_port()`, the port a TLS connection defaults to:
  8443 for ClickHouse, `default_port()` for PostgreSQL and MySQL, 0 for
  SQLite. The dialog moves the port between `default_port()` and
  `tls_port()` when the TLS mode changes, only while it holds the other
  one; where the two are equal nothing moves.
- New: `Driver::writes()`: false for ClickHouse, true for the others.
  `Connection::connect_with` opens a session of a driver that does not
  write `Access::ReadOnly` whatever was asked. The adapter's `write`
  answers `Error::ReadOnly`; a `ScriptMode::Write` run is refused before
  anything is sent, as on every read-only session.
- URLs: `clickhouse://user:pass@host[:port]/db` reads `sslmode`,
  `ssl-mode`, `ssl_mode`, `sslrootcert` and `ssl-ca` as the other
  engines' URLs do. `http://…` is `disable` on 8123; `https://…` is
  `verify-full` on 8443. The empty database is the user's default.
- SSH as for PostgreSQL and MySQL: `Connection::connect_with` opens the
  tunnel and passes its port as `via`.
- `server_version` is `SELECT version()`. `session_zone` is the
  `X-ClickHouse-Timezone` header of the first answer.

### Catalog

Databases are schemas, as on MySQL.

- `list_databases`: empty. `list_schemas`: `system.databases`. In the
  app, `is_system_schema` (`src/model.rs`) names `system`,
  `INFORMATION_SCHEMA` and `information_schema`.
- `list_objects`: `system.tables` for the schema. `engine = 'View'` is a
  view, `MaterializedView` a materialized view (that kind's doc stops
  saying PostgreSQL only), anything else a table (`Distributed`,
  `Dictionary`, `Kafka` among them). `total_rows` is the estimate.
- `describe`: `system.columns` for the columns: type, `Nullable(…)` for
  nullable, `default_kind` and `default_expression` (`MATERIALIZED` and
  `ALIAS` are `generated`; `DEFAULT` is the default), comment, and an
  `Enum8`/`Enum16`'s labels as `allowed_values`. No primary key: a
  ClickHouse `PRIMARY KEY` is a sorting key with duplicates. The sorting
  key (`system.tables.sorting_key`, an expression) and each row of
  `system.data_skipping_indices` are non-unique `IndexInfo`s (method
  `sorting key`, or the skipping index's type), with `key_columns`
  `None`. No foreign keys either way. `row_key` is therefore `None`, and
  the comment is `system.tables.comment`.
- `ddl`: `SHOW CREATE TABLE`, and `SHOW CREATE DICTIONARY` for an object
  whose engine is `Dictionary` (the plan checks which the server wants).
  `Ddl::source` is `Stored`: the server keeps the definition. One
  statement, so `laid_out` makes no sections.

### Rows

- `fetch_rows` and `count_rows` build their SQL in `clickhouse/rows.rs`:
  identifiers in backticks (a backtick and a backslash escaped), `ILIKE`
  for contains, `LIMIT n + 1 OFFSET m` in the SQL. `LIMIT`, not
  `max_result_rows`: a sort on a column outside the key is then a top-N
  partial sort on the server, not a sort of the whole table.
- Each page first asks for the table's columns, their types and its
  sorting key. A column is named only where that list has it.
- Values are never spliced into SQL. A filter's value is a parameter
  `{p1:String}` sent as the body's `param_p1` part, in the escapes of
  `TabSeparated`, and cast to the column's type in the SQL. A statement
  takes at most 2,000 of them, 128 KiB each (the server's own limit for a
  field) and 4 MiB in all.
- A cast makes another value of one that does not fit (`300` is the
  `UInt8` 44, `2200-01-01` the `Date` 2149-06-06, 30 February 2 March), so
  a value is checked against the type before anything is sent, and one
  that does not fit is refused. A day or a moment past `Date` or
  `DateTime` is compared as `Date32` or `DateTime64`.
- `Array`, `Tuple`, `Map`, `JSON`, `Variant`, `Dynamic`, `Time`, intervals
  and types not known are compared as the text `toString` gives, with no
  order. An aggregate function's state is compared with nothing.
- With no sort chosen, and after the sort that is, rows are ordered by the
  plain columns the sorting key starts with (none for `tuple()` or a key
  that starts with an expression): the key's own text goes into no
  statement. `ordered_by_key` stays false: the key allows duplicates, so
  `OFFSET` over ties is not stable, and the grid keeps its unordered
  notice.
- `*` leaves `ALIAS` and `MATERIALIZED` columns out. They can be filtered
  and sorted by.
- `raw_where` is refused, and nothing is sent: `readonly=1` does not stop
  `file()`. The checker below reads whole statements; the grid's own
  condition is not put through it yet.
- No row is shown to a user who may not read every column: the error says
  so.
- `lookup` answers an empty page: there are no foreign keys to look up.

### Types

- `class.rs` gains a ClickHouse parser over the spike's `kind`, which
  unwraps `Nullable(…)` and `LowCardinality(…)` first: integers as
  `Integer { min, max }` (`UInt64` and wider as text over `i64`, as on
  MySQL), `Decimal(P, S)`, floats, `Bool`, `String` and `FixedString`
  as text (bytes where they are not UTF-8), `UUID`, `IPv4`, `IPv6`,
  enums, `JSON`, and `Array`, `Tuple`, `Map`, `Nested`, `Variant`,
  `Dynamic` as other.
- `temporal()` reads `Date`, `Date32`, `DateTime`, `DateTime64(p)`,
  `Time` and `Time64`; a type that names its zone (`DateTime('UTC')`,
  `DateTime64(3, 'Asia/Tokyo')`) is shown in it, else in the session's.
- A comparison is a `UInt8`, so `a = b` shows 0 or 1: the server's type,
  shown as it is.

### Errors

Any status but 200 is the server's error with
`X-ClickHouse-Exception-Code`; one written after the rows began is read
as the spike does (a line ending `\r\n`, tagged or not). 394 is
`Cancelled`, 159 `Timeout`, 516 and 194 `Auth`, the rest `Query` with
the code (164, `READONLY`, among them: the server's sentence says why).
A lost connection is `ConnectionLost`.

## The SQL editor

### Lexing (`sql.rs`, `Dialect::ClickHouse`)

As probed on 25.8:

- Comments: `--` (no space needed after it), `//`, `#` followed by a space
  or `!`, and `/* */`, which nest as on PostgreSQL. `/*! */` is a comment,
  not run as on MySQL. Any other `#` is an error.
- Strings: single quotes, with backslash escapes and a doubled quote.
  Heredocs `$$…$$` and `$tag$…$tag$`, whose tag may start with a digit. A
  tag with no end starts a name.
- Names: backticks (a backtick doubled) and double quotes. `$` may be
  part of a word.
- After a name or a closing bracket a dot is a part's (`t.1.2`), and not a
  number's.

The splitter, the highlighter and the checker read one lexer
(`sql/clickhouse/lex.rs`), which passes over a text once.

### The checker (`sql/clickhouse`)

This replaces the allowlist of first keywords and the `readonly=2` planned
here at first: under `readonly=1` the server still ran `file()`,
`* APPLY(file)`, `EXPLAIN SELECT file()` and `DESCRIBE TABLE url()`.

- A statement is read by a grammar of its own, and each token must have a
  place in it. What the grammar does not know is refused. The refusal
  gives the line and column and repeats nothing that was typed.
- It takes `SELECT` with `WITH`, joins, `UNION`, `EXCEPT`, `INTERSECT`,
  grouping, windows and limits; `EXPLAIN` of one with options that are 0
  or 1; `DESCRIBE` and `EXISTS` of a table by name; `SHOW DATABASES`,
  `TABLES`, `DICTIONARIES`, `COLUMNS` and `CREATE TABLE`.
- It has no place for `SETTINGS`, `FORMAT`, `INTO`, `WITH TOTALS`, `APPLY`,
  `{name:Type}`, `SET` or `USE`.
- A function is called only by an unquoted name on a fixed list
  (`functions.rs`), at any depth. Table functions are `numbers`, `zeros`
  and `generateSeries` alone. Where a function takes another
  (`arrayMap`), that one is written out (`x -> …`): the server reads a
  bare name there as a user's function.
- What is sent is written again from the tokens: no comments, and a
  heredoc as a plain string. Names and functions keep their spelling.
- At most 256 KiB a statement, 48 levels, 100 statements and 1 MiB a
  script.

A user can make a function of any name the server does not itself
register: `SUM` beside `sum`, or `sumIf`. So before a script runs, one
statement asks the server, and the script is refused unless:

- each listed function is registered as the server's own;
- one in other letters (`COUNT`) is of a function read in any case;
- one with a combinator (`sumIf`, and what the server makes of `DISTINCT`
  and `FILTER`) is of an aggregate and of combinators the server lists;
- none of these names is listed as a user's.

The last point assumes that `system.functions` shows the user every row and
stays as it was until the script has run. A row policy on that table, or a
function made meanwhile, would get past it. Whoever can do that could as
well change a view: what a view, or a table of an engine such as `URL`,
reads is not checked either.

`sql::refusal` still refuses all of ClickHouse's SQL, and so does every
path of a program's.

### Running a script

- Every statement is checked before the first is sent. They run in order,
  each one POST under `readonly=1`, sent once, with `limit` rows kept. There
  is no server session, so nothing passes from one to the next. The same
  question as above checks that they run in the connection's database.
- The first error ends the run, and what ran before keeps its result. An
  error is said by its code in our words; of a syntax error the place is
  kept.
- One result holds at most 64 MiB here, and a script's 256 MiB together.
  The server's own memory has no cap of ours.
- Cancel: `KILL QUERY WHERE query_id = '…' ASYNC` on the pool's second
  connection; `StopFlag` is read before each statement and while it runs.
  One that has not ended five seconds after a stop is left, and the
  session stops it before it sends anything else. A killed statement ends
  with code 394, `Error::Cancelled`; 159 is `Error::Timeout`.
- The formatter leaves ClickHouse's SQL as it is.

## Agents (MCP)

- An agent's read runs under `readonly=1` (no `SET`, no top-level
  `SETTINGS`, no `url()` or `file()`), with the agent's limits as
  `max_result_rows` and `max_execution_time`: a `SETTINGS` in a subquery
  does not lift them (probed). `check_read` also refuses a `SETTINGS`
  clause at any depth, read from sqlparser's tree (a query's `settings`),
  not from words, so `system.settings` stays readable.
- `check_read` takes the allowlist above without `SET` and `USE`, then
  parses with sqlparser's `ClickHouseDialect`; what it cannot parse is
  refused, as on the other engines.
- `effects` refuses, as a second fence behind `readonly=1`, every table
  function but those that only make rows (`numbers`, `numbers_mt`,
  `zeros`, `zeros_mt`, `values`, `generateRandom`, `null`): an allowlist,
  since ClickHouse adds table functions each release. A table function
  is found by its place in sqlparser's tree (a table with arguments, at
  any depth, under sqlparser's recursion limit), not by its name: `file`,
  `null` and `values` are scalar functions too. Of scalar functions it
  refuses `file` (it reads a file in `user_files` under `readonly=1`,
  probed), `sleep` and `sleepEachRow`, as PostgreSQL's and MySQL's lists
  refuse theirs.
- Placeholders are ClickHouse's own: the agent writes `{p1:Type}`,
  `{p2:Type}`, …, where the n-th value it sends is `p<n>` and is sent as
  the body's `param_p<n>` part. A name may repeat; any other name, a `pN` past the
  values sent, or braces holding anything but a placeholder token, is
  refused. The server binds them. For sqlparser, which
  reads `{p:String}` as a dictionary, each placeholder is handed over as
  `NULL` at the same place; what is sent is the text as written. The MCP
  connection listing names the style.
- A connection that hides a table or masks a column
  (`Sources::guards_anything`) refuses every agent read on it, with the
  sentence "ClickHouse connections cannot hide tables or mask columns
  from agents yet". The agent settings of a ClickHouse connection say so
  beside those controls. `agents_catalog` answers `Error::Unsupported`;
  nothing asks it while nothing is guarded. In `agent/hidden.rs` and
  `hidden/masked.rs`, the ClickHouse arms are unreachable for that
  reason and answer as SQLite's do where a type is needed.
- What an agent sent goes into the log of calls only, and an error's
  code, not its words, as for the other engines.

## The app

- The connection dialog offers ClickHouse in its engine choice
  (`choice.rs`), with the URL placeholder
  `clickhouse://user@host:8123/database`, TLS and SSH as for PostgreSQL
  and MySQL, and the port moving with the TLS mode (above).
- The read-only box is ticked and disabled for ClickHouse, with the line
  "ClickHouse connections open read-only".
- `connections.toml` keeps the driver as `clickhouse`; `managed.rs`
  rules match it by that key.
- The tree lists the system databases as system schemas; the bare schema
  is the spec's database, else `default`.
- The grid is read-only, as for any table without a row key: no edit,
  insert, delete, duplicate or lookup. Structure lists the sorting key
  and skipping indexes; the DDL view shows `SHOW CREATE`. In
  `ui/ddl.rs`, code 497 (`ACCESS_DENIED`) is a refused read, with
  "The connection's user can't run SHOW CREATE here. Rows and Structure
  still work."
- `ui/format.rs`'s `refuses_writes` takes code 164 (`READONLY`).
- `src/dates.rs` and `src/edit.rs` take the ClickHouse types (above);
  `labels.rs`, `env.rs`, `session.rs`, `review.rs` and the workspace and
  start screens name the engine where they name the others.

## Testing

- Unit tests: the reader (moved with its tests), URL parsing, the
  lexing (nested comments, `#` forms, heredocs, `{name:Type}`), the
  allowlist with every probed `EXPLAIN` form, `raw_where`'s refusals,
  `effects`, placeholders, the type classes and `temporal()`, the
  `prefer` decision, `tls_port` and `writes` for every driver.
- Headless UI tests (`src/testing.rs`): ClickHouse in the dialog, the
  read-only box locked, the port following TLS, the agent settings'
  sentence.
- Against the compose server, gated by `TABLETIST_TEST_CLICKHOUSE_URL`:
  a Bookshop fixture (`crates/tabletist-db/fixtures/clickhouse.sql`);
  the catalog, rows, counts, filters, sorting, `raw_where` and DDL;
  scripts with `SET`; cancel; every row of the probe table at the level
  each kind of request sends; TLS on 8443 with a test certificate in
  `compose/clickhouse/` for each `TlsMode`; a tunnel through the `ssh`
  service to `clickhouse:8123`, with TLS's name checked against the real
  host; agents' reads, refusals and the guarded-connection refusal.
- A `clickhouse integration` job in `ci.yml` beside the PostgreSQL,
  MySQL and SSH ones, with the `clickhouse`, `agent` and `ddl` suites.
  AGENTS.md's integration-test lines gain the `clickhouse` service and
  `TABLETIST_TEST_CLICKHOUSE_URL`.
- `tests/engines.rs` holds as it is: no `==`, `!=` or `matches!` on the
  enums.

## Website

As built: `docs/src/content/docs/connections.md` (the engine, its rights, its
URLs, what stays with the server), `browsing-data.md` (order, filters, values,
exports), `sql-editor.md` (what runs, the functions, the limits) and a line
where the other pages list engines. The product page is an entry of
`docs/src/data/databases.ts`. No docs page names a version. What no release
has is marked by `NEXT` in `docs/src/data/site.ts`, the notes of
`PageTitle.astro`, and one sentence in `connections.md` and one in the README,
which go when it ships.

## Phases, a plan each

Each phase leaves `main` working and its checks passing.

1. **Transport.** `clickhouse/http.rs` with TLS, the `prefer` probe, the
   pool, `KILL QUERY`; the reader moved; the ureq spike removed; the
   compose TLS port and certificate. Its server tests use the hidden
   `clickhouse` module's `Session` from `tests/clickhouse.rs`; the tunnel
   test is in-crate (`ssh::Tunnel` is crate-private), runs only with both
   the SSH and the ClickHouse URL variables set, and opens its tunnel with
   `ssh::Tunnel::open` itself. A kept
   connection the server closed while idle is replaced once, not a lost
   session. Nothing names a
   `Driver` yet.
2. **Engine.** `Driver::ClickHouse` and `Dialect::ClickHouse`, URLs,
   `tls_port` and `writes`, the adapter (catalog, rows, count, DDL,
   scripts), lexing and the allowlist, types, errors; the fixture and the
   CI job. Every match in the app and in the agent code compiles here
   with its final answer where it is small (labels, dates, formats,
   `refuses_writes`, `ui/ddl.rs`), and with two holds until their phase:
   the dialog's engine choice does not list ClickHouse and a pasted
   `clickhouse://`, `http://` or `https://` URL is refused there as "not
   offered yet" (phase 3); every agent read on a ClickHouse connection
   is refused and the MCP listing leaves those connections out (phase 4).
3. **App.** The dialog's choice and URLs, the read-only box, the port
   moving with TLS, tree, structure, managed rules.
4. **Agents.** `check_read`, `effects`, placeholders, the guarded
   refusal, the MCP listing.
5. **Website.**

## Not in this spec

Writes of any kind (editor, grid, insert), hiding and masking for
agents, ClickHouse Cloud's idle wake-up shown as connecting, the native
TCP protocol, compression.
