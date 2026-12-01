# Oracle support: SQL semantics the adapter must handle

Companion to [oracle-support.md](oracle-support.md). Each item says what
Oracle does, where Tabletist's code meets it today (path and line, at the
commit this plan was written on), and what the Oracle arm must do. Oracle
documentation root: <https://docs.oracle.com/en/database/oracle/oracle-database/19/sqlrf/>.
Behaviour stated from the Oracle SQL Language Reference is **[V]** only
where a URL is given; the rest is standard, long-stable Oracle behaviour
marked **[K]** (known, to be pinned by an integration test against
`gvenzl/oracle-free` in phase 1, not re-read for this plan).

## Names

- **Case folding.** A bare name is folded to UPPER case; a quoted name
  keeps its case. `select * from orders` reads `ORDERS`. **[K]**
  - `Dialect::ident` (`crates/tabletist-db/src/dialect.rs` around line
    283) writes a bare name only when it is safe; PostgreSQL's rule is
    "plain word in lower case". Oracle's arm: a plain word in UPPER case
    that is not reserved (`reserved.rs`), at most 128 bytes (30 before
    12.2: read `Connection::max_identifier_length()` of the driver
    **[V]**, <https://docs.rs/oracledb/latest/oracledb/struct.Connection.html>).
  - Autocomplete (`complete.rs`, `tabletist-core/src/completion.rs`) must
    offer catalog names as stored (upper case) and match the typed prefix
    case-insensitively for bare names.
- **Quoting.** Double quotes. A quoted identifier **cannot contain a
  double quote at all** (no doubling escape). **[V]** `enquote_name` doc:
  "embedded quotes are not allowed in quoted identifiers"
  (<https://docs.rs/oracledb/latest/oracledb/>). `Dialect::quote_ident`
  (`dialect.rs` lines 264-276) returns `String`; the Oracle arm must
  refuse such a name. Options: make the Oracle arm return an error through
  a new `try_quote_ident`, or reject at the catalog layer (a name with `"`
  cannot exist in Oracle, so only user-typed names can carry one). Decide
  in phase 1; recommended: names come only from the catalog, and a
  user-typed one is checked where it is typed.
- **Schemas are users.** `list_databases` has nothing to list (one
  database per connection: the PDB or service); `list_schemas` lists
  users that own objects. On a fresh database that is ~40 Oracle-maintained
  accounts (`SYS`, `SYSTEM`, `XDB`, `MDSYS`, ...). Hide them by default
  with `ALL_USERS.ORACLE_MAINTAINED = 'Y'` (12.1+) **[K]**, behind a
  "Show system schemas" choice later. Default schema: `SYS_CONTEXT('USERENV',
  'CURRENT_SCHEMA')`.

## Paging, counting, streaming

- **No `LIMIT`.** 12.1+ has `OFFSET n ROWS FETCH NEXT m ROWS ONLY`;
  before that, nested `ROWNUM`. **[V]**
  <https://docs.oracle.com/en/database/oracle/oracle-database/19/sqlrf/SELECT.html>
  The thin driver needs 12.1+ anyway, so use `OFFSET/FETCH` only.
  - Sites: `dialect.rs` line 1296 (`... LIMIT 2{lock}` in
    `select_row`), lines 1324 and 1332 (`LIMIT ? OFFSET ?` and the
    literal form in `select_rows`), `shown_rows`, `export_rows`,
    `lookup` (line 1474), and every `LIMIT` the agent and the SQL editor
    add (grep `LIMIT` in `agent.rs`, `pg/script.rs`, `mysql/script.rs`).
  - `OFFSET/FETCH` needs an `ORDER BY` to be stable; without a key, order
    by `ROWID` for tables (not for views).
- **Bind placeholders** are `:1`, `:2` or `:name`, never `?`.
  `Dialect::placeholder` (`dialect.rs` line 311) returns `"?"` for every
  engine today; it becomes a match, and the Oracle arm numbers them.
  `agent.rs` line 324-325 tells agents the placeholder syntax per dialect
  ("$1, $2 and so on" / "?"): the Oracle arm says ":1, :2 and so on".
- **Count** `SELECT COUNT(*) FROM t WHERE ...` is fine. An estimate comes
  from `ALL_TABLES.NUM_ROWS` (statistics, may be NULL or stale). **[K]**
- **Streaming**: `Cursor` is an `Iterator` **[V]**; the adapter pulls
  `batch` rows per `spawn_blocking` turn and sends them on the channel
  `stream_rows` / `stream_statement` take (`adapter.rs`).

## Values

| Oracle | What it means for Tabletist |
| --- | --- |
| `''` is `NULL` in `VARCHAR2`/`CHAR` | An edit that sets a cell to empty text stores NULL; the grid then shows NULL. The review SQL and the conflict check must compare with `IS NULL`, not `= ''`. Document it on the website. **[K]** |
| `DATE` has a time part to the second | Map to the app's "moment without zone" kind, not "date": `tabletist-core/src/dates.rs` (99 match sites) and `ui/calendar.rs`, `ui/date_line.rs` decide per dialect what a date cell edits as. **[K]** |
| `TIMESTAMP(p)`, `WITH TIME ZONE`, `WITH LOCAL TIME ZONE` | Fractional seconds to 9 digits; TZ keeps a region or offset; LTZ is shown in the session zone (`session_zone()` in the adapter: `SESSIONTIMEZONE`). **[K]** |
| `NUMBER(p,s)`, `NUMBER` without precision, `FLOAT(b)`, `BINARY_FLOAT/DOUBLE` | `NUMBER` is decimal up to 38 digits; keep it as text exactly as the driver gives (`OracleNumber`), never through `f64`. `NUMBER(1)` is often a boolean by convention; do not guess. |
| `BOOLEAN` (23ai+ columns) | Map to the boolean kind; absent before 23ai. **[V]** `DB_TYPE_BOOLEAN` doc on docs.rs |
| `CLOB`/`NCLOB`/`BLOB`/`BFILE` | Locators. The grid shows a preview (first N characters / bytes) read through the LOB; the row inspector reads more on demand. Cannot be compared with `=` in a WHERE (use `DBMS_LOB.COMPARE` or leave them out of the conflict check). Cannot `ORDER BY` or `GROUP BY`. |
| `LONG`, `LONG RAW` | Deprecated; one per table, cannot be in WHERE, cannot be selected through `CAST`. Show; never edit. Catalog views use `LONG` (`ALL_VIEWS.TEXT`, `ALL_TAB_COLUMNS.DATA_DEFAULT`): read them through the driver as text. |
| `RAW(n)` | Bytes; hex in the grid like other engines' bytes. |
| `ROWID`/`UROWID` | Pseudo-column. Use as the row key for editing a table without a primary key (`SELECT ROWID, t.* ...`), as PostgreSQL's `ctid` is not used today: decide in phase 2. Invalid after row movement. |
| `INTERVAL YEAR TO MONTH`, `DAY TO SECOND` | Text in the grid; read-only editing in v1. |
| `XMLTYPE`, `JSON` (21c+), `VECTOR` (23ai+), object types, `SDO_GEOMETRY` | Text where the driver gives text, otherwise "(object)" placeholder; read-only. |

`Dialect::as_text` (`dialect.rs` around line 315) casts a column to text
(`CAST(c AS TEXT)`); Oracle has no `TEXT`. Use `TO_CHAR(c)` for numbers and
dates, `DBMS_LOB.SUBSTR(c, 4000, 1)` for CLOB, `RAWTOHEX` for RAW. A plain
`CAST(c AS VARCHAR2(4000))` fails on LOBs. **[K]**

## Catalog

Read through the `ALL_*` views: they show what the connected user can see,
need no extra privilege beyond `CREATE SESSION` plus object grants. `DBA_*`
need `SELECT_CATALOG_ROLE` or `SELECT ANY DICTIONARY`; do not depend on
them. `USER_*` only show the user's own schema. **[K]**

| Need | View(s) |
| --- | --- |
| Schemas | `ALL_USERS` (+ `ORACLE_MAINTAINED`), only those with objects: `SELECT DISTINCT OWNER FROM ALL_OBJECTS` is slow on big dictionaries; prefer `ALL_USERS` and show empty ones |
| Objects | `ALL_OBJECTS` (`OBJECT_TYPE` in TABLE, VIEW, MATERIALIZED VIEW, SEQUENCE, SYNONYM, PROCEDURE, FUNCTION, PACKAGE, TRIGGER, TYPE), `ALL_TABLES` (excludes views; `TEMPORARY`, `IOT_TYPE`, `NESTED`), `ALL_VIEWS`, `ALL_MVIEWS` |
| Columns | `ALL_TAB_COLUMNS` (`DATA_TYPE`, `DATA_LENGTH`, `CHAR_LENGTH`, `DATA_PRECISION`, `DATA_SCALE`, `NULLABLE`, `DATA_DEFAULT` as LONG, `COLUMN_ID`), `ALL_TAB_IDENTITY_COLS` (12.1+), `ALL_TAB_COLS` for hidden/virtual columns (`VIRTUAL_COLUMN`, `HIDDEN_COLUMN`) |
| Comments | `ALL_TAB_COMMENTS`, `ALL_COL_COMMENTS`; written with `COMMENT ON TABLE / COLUMN` (sqlparser's `OracleDialect::supports_comment_on` is true **[V]** local source) |
| Constraints | `ALL_CONSTRAINTS` (`CONSTRAINT_TYPE` P, U, R, C; `R_CONSTRAINT_NAME` for FKs; `SEARCH_CONDITION` is LONG, `SEARCH_CONDITION_VC` 12.1+), `ALL_CONS_COLUMNS` |
| Indexes | `ALL_INDEXES`, `ALL_IND_COLUMNS`, `ALL_IND_EXPRESSIONS` (function-based) |
| Sequences | `ALL_SEQUENCES` |
| Synonyms | `ALL_SYNONYMS` (show under the schema; opening one opens its target) |
| Triggers | `ALL_TRIGGERS` |
| DDL | `DBMS_METADATA.GET_DDL(type, name, schema)` returns a CLOB. For another user's objects it needs `SELECT_CATALOG_ROLE` (otherwise ORA-31603). Fallback: build DDL from the catalog views as `ddl.rs` does for other engines. **[K]** |

Large dictionaries (E-Business Suite, SAP) have tens of thousands of
objects per schema: list per schema, never across all of them, and push
`OWNER = :1` into every query.

## Scripts and the SQL editor

- **Statement end.** `;` ends a SQL statement. A PL/SQL block (`DECLARE`
  / `BEGIN ... END;`, and `CREATE [OR REPLACE] PROCEDURE | FUNCTION |
  PACKAGE [BODY] | TRIGGER | TYPE [BODY]`) contains `;` and ends with a
  line holding only `/` (SQL*Plus convention). The `;` that ends a SQL
  statement is **not** sent to the server (ORA-00933/ORA-00911 if it is),
  but the `;` after `END` of a block **is** part of the block. **[K]**
  - `sql::statements` (`crates/tabletist-db/src/sql.rs` line 614) splits a
    script on the tokenizer's `;`. The Oracle arm needs a block-aware
    splitter: after a `DECLARE`, `BEGIN`, or a `CREATE ... PROCEDURE/...`
    head, collect until a line with only `/`; elsewhere split on `;`.
    Reuse the tokenizer so quotes and comments are respected.
  - `sql::statement_at` (line 659) uses those boundaries for "run the
    statement under the cursor": same rule.
- **Tokenizer** (`sql::tokenize`, line 251): Oracle strings are `'...'`
  with `''` escape, no backslash escapes; `q'[...]'` / `q'{...}'` /
  `q'<...>'` / `q'!...!'` alternative quoting **[V]** (sqlparser's
  `OracleDialect::supports_quote_delimited_string` is true, local source
  `sqlparser-0.63.0/src/dialect/oracle.rs`); `N'...'` national strings;
  `--` and `/* */` comments, no nesting; `"..."` identifiers; `:name` and
  `:1` binds; `@` and `@@` are SQL*Plus script includes (not supported:
  refuse with a sentence); identifier characters `$`, `#` (sqlparser
  allows `$ # @` in identifier parts **[V]** same file).
- **Keywords** (`sql::keywords`, line 149) and **reserved words**
  (`reserved.rs`): add an Oracle list from `V$RESERVED_WORDS` (needs a
  privilege; copy it once from the 19c reference into source, as the
  other lists are). <https://docs.oracle.com/en/database/oracle/oracle-database/19/sqlrf/Oracle-SQL-Reserved-Words.html>
- **Formatter** (`crates/tabletist-db/src/sql/format.rs`, 26 match sites):
  start by formatting Oracle like PostgreSQL for SQL, and leave a PL/SQL
  block untouched (a block formatter is v3).
- **SQL*Plus commands** (`SET`, `SHOW`, `DESC`, `SPOOL`, `EXEC`, `PROMPT`)
  are client commands, not SQL. v1: refuse with a sentence naming the
  command. `EXEC p(1)` could be rewritten to `BEGIN p(1); END;` later.
- **DBMS_OUTPUT**: enabling and reading it after a block is a v3 feature.

## Transactions and the read-only fence

- `ScriptMode::ReadOnly` (`crates/tabletist-db/src/script.rs` line 12)
  promises "one read-only transaction, rolled back whatever the script
  did". Oracle has `SET TRANSACTION READ ONLY` as the first statement of a
  transaction: DML then fails with ORA-01456. **[K]**
- **But DDL commits implicitly** before and after it runs, which ends the
  read-only transaction; DDL is not stopped by it. **[K]** And a function
  declared `PRAGMA AUTONOMOUS_TRANSACTION` called from a `SELECT` can write
  and commit in its own transaction. **[K]** So the server-side fence is
  weaker than PostgreSQL's (`default_transaction_read_only`,
  `pg.rs` line 407) or MySQL's (`START TRANSACTION READ ONLY`,
  `mysql.rs` line 2217). The Oracle adapter must therefore:
  1. refuse every statement that is not a query before it reaches the
     server in read-only mode (statement kind from sqlparser with
     `OracleDialect`, as `agent.rs` does for agents, plus the app's own
     tokenizer for PL/SQL heads), and
  2. say on the website and in the connection dialog that a truly
     read-only Oracle connection needs a database user with only
     `SELECT` grants.
  3. A user function in a query stays a hole (an autonomous-transaction
     function writes). The agent fence (`agent.rs`) must refuse calls to
     functions that are not built in on Oracle (or every function outside
     an allow-list), the same idea as the existing per-dialect lists
     around `agent.rs` lines 916-1013.
- `ScriptMode::Write` promises "committed when every statement succeeded,
  rolled back after the first error". With DDL in the script, everything
  before the DDL is already committed. The editor must warn when a write
  script holds DDL on Oracle (MySQL has the same implicit commit: check
  what `mysql/script.rs` says today and reuse its wording).
- Isolation: Oracle's default `READ COMMITTED`; `SERIALIZABLE` exists.
  Locks: `SELECT ... FOR UPDATE [NOWAIT | WAIT n]` for the conflict check
  (`Dialect::select_row` takes `lock: bool`, `dialect.rs` line 1284).
  `Dialect::busy` (line 1256) decides which error means "row is locked":
  ORA-00054 (resource busy with NOWAIT) and ORA-30006 (WAIT timeout).

## The agent fence and sqlparser 0.63

- sqlparser 0.63 has `OracleDialect` (`src/dialect/oracle.rs`, exported
  as `sqlparser::dialect::OracleDialect`). **[V]** local copy in
  `~/.cargo/registry/src/*/sqlparser-0.63.0/`. It turns on `CONNECT BY`,
  outer join `(+)`, `MATCH_RECOGNIZE`, `q'...'` strings, optimizer hint
  comments, `COMMENT ON`, `EXECUTE IMMEDIATE`, `||` precedence, and turns
  **off** boolean literals.
- `agent.rs` picks the parser's dialect in one match (lines 531-535): add
  `Dialect::Oracle => &OracleDialect {}`.
- Not covered by sqlparser **[U]**, to test in phase 1: PL/SQL blocks
  (they would not be reads anyway: refuse anything that does not parse as
  a `Query`), `FETCH FIRST ... WITH TIES`, `PIVOT/UNPIVOT`, flashback
  `AS OF TIMESTAMP`, `SAMPLE`, `MODEL` clause, `JSON_TABLE`. A read that
  does not parse is refused (the module's rule: "text it cannot read
  included"), which is safe but may annoy; list what users hit.
- The other per-dialect lists in `agent.rs` (lines 597-598, 822-825,
  887-890, 916-1036): what functions or settings are refused, which names
  are system schemas, which characters start a bind. Oracle arms: refuse
  `DBMS_*`, `UTL_*` (`UTL_HTTP`, `UTL_FILE`, `UTL_SMTP`), `SYS.*`
  packages, `DBMS_LOCK.SLEEP`, `DBMS_PIPE`, `HTTPURITYPE`, `XMLTYPE` on a
  URL, and every user-defined function (autonomous transactions); bind
  starters `:`.
- Hidden tables and masked columns (`agent/hidden.rs`, `agent/hidden/masked.rs`)
  read the plan of a query on PostgreSQL and MySQL to see which tables it
  scans. Oracle: `EXPLAIN PLAN FOR <q>` writes into `PLAN_TABLE` (a
  write, but to a global temporary table in recent versions) then
  `DBMS_XPLAN.DISPLAY`; or `V$SQL_PLAN` (needs privilege). v1 recommendation:
  on Oracle, agents get Off or Read without hidden tables or masked
  columns, the same restriction Files has (`Refusal::NotKeptOnFiles`
  precedent in the Files plan), until phase 3.

## Cancel

See [oracle-support.md](oracle-support.md#cancel): the thin protocol's
break/reset exists in python-oracledb (`Connection.cancel()` **[V]**
appendix A), but the Rust beta has no method for it **[V]**.

## Connection forms

| Form | Example | v1 |
| --- | --- | --- |
| Easy Connect, service name | `host:1521/FREEPDB1` | yes (default form: Host, Port, Service) |
| Easy Connect Plus | `tcps://host:2484/svc?wallet_location=/p&ssl_server_dn_match=true` | yes as a pasted string **[U]** which parameters the Rust driver reads |
| SID (old) | `(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=h)(PORT=1521))(CONNECT_DATA=(SID=ORCL)))` | yes: a "SID" choice that builds the descriptor |
| TNS alias | `PRODDB` with `tnsnames.ora` in a folder | yes: alias + folder (`Config::set_config_dir` **[V]**); default folder `$TNS_ADMIN` |
| Wallet (mTLS, Autonomous DB) | folder with `ewallet.pem` + `tnsnames.ora` | yes: wallet folder and wallet password (password in the keyring like other secrets) |
| SSH tunnel | as other engines | yes: `ssh::Tunnel::open` (`ssh.rs` line 403) gives a local port; the connect string then names `127.0.0.1:<port>`. A TNS alias with its own host cannot be tunnelled: refuse that combination |
| URL | `oracle://user@host:1521/service` | new scheme in `spec.rs` URL parsing; not a standard Oracle form, document it |
| SYSDBA etc. | auth mode | v3 (`Config::set_auth_mode` **[V]**) |
| NNE-only server | | no (thin cannot); clear error "this server requires Oracle Native Network Encryption, which Tabletist does not support; ask for TLS" |
| Kerberos, RADIUS, OS auth, SEPS (`cwallet.sso`) | | no |
