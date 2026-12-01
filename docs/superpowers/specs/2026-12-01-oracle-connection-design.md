# The Oracle connection type

A sixth connection type, **Oracle**, for Oracle Database 19c and later.
Version 1 reads: it browses schemas, tables, views, materialized views,
sequences and synonyms, shows structure and DDL, pages through rows, runs
SQL queries in the editor, exports, and lets agents read. It never writes.
Editing and DDL are run 2.

This is a personal fork, built and run locally. Nothing here is packaged,
released or run in CI: no `release.yml`, AUR, Homebrew, signing or
notarization change, and the Oracle tests run by hand against a local
docker server.

Research and measurements: `documents/plan/oracle-support.md` (the plan, the
owner's decisions of 2026-12-01 and the Phase 0 report at its end),
`documents/plan/oracle-driver-evaluation.md`, `documents/plan/oracle-sql-semantics.md`,
`documents/plan/oracle-test-infra.md`. Precedent followed:
`docs/superpowers/specs/2026-10-30-files-connection-design.md`.

Design canvas: none. The owner decided no design board is needed; the form
is built directly, both looks, from the Files and SQLite forms' parts.

Marks used below: **[V]** measured in Phase 0 on macOS arm64 against
`gvenzl/oracle-free:slim-faststart` (Oracle AI Database 26ai Free,
23.26.3.0.0, PDB `FREEPDB1`) or read in the driver's source; **[K]** known
Oracle behaviour, to be pinned by an integration test in run 1;
**[U]** unverified.

## Delivery: two runs

Asked and answered with the owner on 2026-12-01:

1. **Run 1 (this spec's detail): read-only end to end.** `Driver::Oracle`
   and `Dialect::Oracle` through every match; the vendored, patched thin
   driver and the optional thick mode; the adapter (connect, catalog, rows,
   DDL view, scripts, cancel); the SQL editor's tokenizer, keywords,
   splitter and autocomplete; agents Off or Read; the form with its
   Advanced section; the list rows; `connections.toml`; the website.
2. **Run 2: editing and DDL.** Grid edits, insert, delete, the review SQL,
   the conflict check, `ROWID` as a key, empty text as NULL, Write-mode
   scripts and the DDL actions: `docs/superpowers/plans/2026-12-01-oracle-2-editing-ddl.md`.

Later, item by item and on demand (not planned): hidden tables and masked
columns for agents, `DBMS_OUTPUT`, a plan view, program units in the tree,
SYSDBA, Easy Connect Plus options in the form, a PL/SQL formatter.

## Decisions taken with the owner

| Question | Decision |
| --- | --- |
| Where it runs | Local use only: no release, packaging, CI, signing or licence work. The Instant Client is never redistributed |
| Driver | `oracledb` 26.0.0-beta.6 (Oracle's pure-Rust thin driver), vendored in `vendor/oracledb` with three small patches; `oracle-rs` was the fallback and was not needed |
| TLS stack | ring only; aws-lc is not accepted |
| Thick mode | Opt-in, through the `oracle` crate (ODPI-C) behind the cargo feature `oracle-thick`, chosen at run time by the **Client library folder** setting; empty means thin. The default build is pure Rust |
| Minimum server | 19c. 11g and 12c are not goals |
| v1 | Read-only. Editing and DDL are run 2 |
| Form | Host, port and service name up front; SID, TNS alias and wallet under **Advanced** |
| Schemas | All, Oracle-maintained ones included, with no setting to hide them |
| Agents | Off or Read |
| Test server | `gvenzl/oracle-free` (23ai, here 26ai Free 23.26.3.0.0) in docker only |

## What a v1 Oracle connection does

- Opens a session on a service (or SID, or TNS alias, or wallet), over TCP
  or TCPS, directly or through an SSH tunnel.
- Opens **read-only whatever it is asked**: `read_only` is forced on, as
  `Connection::connect_with` forces it for Files and BigQuery, and the form
  shows the box ticked and fixed.
- Lists every schema the user can see (`ALL_USERS`), the objects in the
  chosen one (tables, views, materialized views, sequences, synonyms; a
  synonym opens its target), and describes each: columns with Oracle types,
  primary, unique, foreign and check constraints, indexes, comments, the
  identity column.
- Shows rows with filter, sort, paging, count, export and lookup, in the
  value forms in the table below.
- Shows a table's DDL (see "DDL view").
- Runs SQL in the editor in Read-only mode (see "Read-only, and what
  Oracle does not fence"), cancels it, keeps history, and completes names.
- Lets agents read (Off or Read).

## The connection fields

Type row: `Oracle` joins SQLite, PostgreSQL, MySQL, BigQuery and Files.
The hint beside it: "Oracle Database 19c and later. Reads only in this
version." Changing Type keeps what was typed, as for the others. The change
-type question (a used connection moved to or from Oracle) is asked as it
is for the other server types: "Its server settings will be removed."

Up front (both looks):

| Field | Notes |
| --- | --- |
| **Host**, **Port** | Port defaults to 1521 (`Driver::Oracle.default_port()`) |
| **Service name** | `FREEPDB1`, `orclpdb1`. The default way in. A service name reaches the pluggable database; see the SID trap below |
| **User**, **Password** | Password in the keyring or asked, as for the others |
| **SSL mode**, **CA certificate** | See "TLS modes" |
| **Connect through SSH tunnel** | See "SSH" |
| **Open read-only** | Ticked and fixed: "Oracle connections open read-only in this version." |
| **Agents** | Off or Read; see "Agents" |

Under **Advanced**, a collapsed row (macOS: the disclosure row of Reading
CSV; Omarchy: `▸ advanced`), closed each time the dialog opens, its summary
saying what it holds ("Service name" when nothing is set):

| Field | Notes |
| --- | --- |
| **Connect with** | **Service name** (the default), **SID**, **TNS alias**, as a segmented choice, one at a time. The choice decides which of the next fields shows |
| **SID** | For an old database with no service name. The form builds `(DESCRIPTION=(ADDRESS=(PROTOCOL=TCP)(HOST=h)(PORT=p))(CONNECT_DATA=(SID=x)))`. Trap **[V]**: on a container database a SID connects to `CDB$ROOT`, where the users of a pluggable database are not. The hint says so |
| **TNS alias**, **Folder with tnsnames.ora** | An alias from a `tnsnames.ora`; the folder defaults to `$TNS_ADMIN` and is picked with **Choose…**. The alias carries its own host and port, so Host and Port are hidden, and **SSH tunnel is off and disabled** with a note (an alias with its own host cannot be tunnelled) |
| **Wallet folder**, **Wallet password** | A folder with `ewallet.pem` (and a `tnsnames.ora`, for an alias), as Autonomous Database gives one. The password goes to the keyring or is asked, never into `connections.toml` or the log. **[U]** nothing was run against a wallet: Phase 0 did not reach 0.2 or 0.4's wallet case |

Kerberos, RADIUS, operating-system authentication and `cwallet.sso` (auto
login wallets) are not supported. SYSDBA and the other administrative
roles are not in v1.

### Saving and Test

- The saved connection is one of three targets: a service (host, port,
  service), a SID (host, port, SID) or an alias (name, folder), plus an
  optional wallet.
- **Test** connects, reads `SELECT 1 FROM dual` and the version, and
  says: "Connected · Oracle 23.26.3.0.0 · 57 ms" **[V]** (57 to 93 ms
  measured for a connect on loopback). A failure keeps the ORA code in its
  words where the driver gives one (see "Errors").
- A TNS alias with no folder and no `$TNS_ADMIN` fails with a sentence of
  the app's, since the driver's is "no configuration directory specified"
  **[V]**: "Set a folder with tnsnames.ora."

### Connection URLs

The URL tab fills the form. New scheme, not a standard Oracle form, so the
website documents it:

```text
oracle://app@db.example.com:1521/ORCLPDB1
oracle://app@db.example.com:1521/ORCLPDB1?sslmode=verify-full&sslrootcert=/etc/ssl/ca.pem
oracle://app@db.example.com:1521?sid=ORCL
oracle:PRODDB?tns_admin=/opt/oracle/network/admin
oracle://app@db.example.com:2484/ORCLPDB1?wallet=/home/me/wallet
```

- The path is the service name; `sid` replaces it; `oracle:ALIAS` names an
  alias, with `tns_admin`; `wallet` names a wallet folder.
- `sslmode`, `sslrootcert` and the password handling are as for the other
  schemes. A password in a URL moves to the password field.
- **[U]** The exact parameter names (`sid`, `tns_admin`, `wallet`) are this
  spec's choice; no other tool defines them.
- Easy Connect Plus strings (`tcps://host:2484/svc?wallet_location=...`)
  are **not** read by the URL tab in v1; the driver reads them
  (`tcp://host:port/svc?connect_timeout=5` connected **[V]**) but which
  parameters it honours was not checked.

### `connections.toml`

Version 11, written only when an Oracle connection is saved, so a
Tabletist that does not know Oracle refuses the file rather than dropping
the entry (as 7 was for Files). The connection's own `[connections.oracle]`
table holds what is Oracle's:

```toml
[[connections]]
id          = "…"
name        = "Bookshop on Oracle"
environment = "local"
read_only   = true
driver      = "oracle"
host        = "localhost"
port        = 1521
user        = "tabletist"
password    = "keyring"
tls         = "disable"

[connections.oracle]
service = "FREEPDB1"
```

`[connections.oracle]` has exactly one of `service`, `sid`, or `alias` (with
`tns_admin`, the folder), and optionally `wallet`, a folder, plus
`wallet_password` (`none`, `keyring`, `ask`). A path under the home folder
is written with `~`. An alias connection has no `host` or `port`. **[U]**
These key names are this spec's choice; the plan names the Rust types
(`OracleTarget::{Service, Sid, Alias}`, `wallet`) only.

## TLS modes

`TlsMode` maps to the protocol; the listener's port decides TCP or TCPS, so
the dialog shows only the modes that mean something:

| Mode | Oracle |
| --- | --- |
| `disable` | TCP (no TLS) |
| `prefer` | Not offered: Oracle has no "if the server can" |
| `require` | TCPS, the certificate not checked against a name |
| `verify-ca` | TCPS, the certificate checked against the CA certificate or the system's roots |
| `verify-full` | TCPS, the certificate and the host name checked (`ssl_server_dn_match`) |

- A CA certificate is a PEM file (a wallet's `ewallet.pem` works). The
  patched driver adds a wallet's certificates to the operating system's
  roots, replacing the published crate's built-in webpki roots **[V] it
  compiles, [U] TCPS was never connected**: the free image has no TLS
  listener, and building a wallet was out of Phase 0's time box.
- The footer's TLS chip says whether the session is encrypted from the
  connect string's protocol.
- **Native Network Encryption** (the Oracle protocol's own encryption, not
  TLS): thin mode cannot do it. Unpatched, thin mode **panics** on a server
  that requires it **[V]** (`todo!()` in `src/messages/connect.rs`); the
  vendored copy returns `ErrorKind::NativeNetworkEncryptionRequired`, which
  the app words as "This server requires Oracle Native Network Encryption,
  which Tabletist's thin mode does not support. Ask for a TLS (TCPS)
  listener, or set the Client library folder in Settings." Thick mode
  connected to the same server **[V]** (`SQLNET.ENCRYPTION_SERVER=REQUIRED`
  and `SQLNET.CRYPTO_CHECKSUM_SERVER=REQUIRED`, 27 ms).

## SSH

As for PostgreSQL and MySQL: `ssh::Tunnel::open` (`crates/tabletist-db/src/ssh.rs`)
gives a local port, and the connect string names `127.0.0.1:<port>`.
**[U]** Not run for Oracle in Phase 0 (item 0.4's SSH case). A tunnel with
TLS `verify-full` checks the certificate against `127.0.0.1`, as MySQL's
does through a tunnel; an Oracle certificate that names the server will
fail that check, and the page says so. A TNS alias cannot use a tunnel.

## Thin and thick mode

| | Thin (default) | Thick (`oracle-thick` feature and a Client library folder) |
| --- | --- | --- |
| Library | `oracledb`, pure Rust, vendored and patched | `oracle` 0.6.3 (ODPI-C), `dlopen`s Oracle's Instant Client |
| Needs | Nothing | An Instant Client the user installs (arm64 on Apple Silicon: Basic Light is enough) |
| Native Network Encryption | No (a clear error) | Yes **[V]** |
| `TIMESTAMP WITH TIME ZONE` | Normalised to UTC: the original offset or region is lost **[V]** | Keeps the offset **[V]** |
| Cancel | The patched `CancelHandle` | `Connection::break_execution()` |
| TNS wallet `cwallet.sso`, Kerberos | No | **[U]** not tried |

- **The setting:** Settings has a **Client library folder** field, empty by
  default (`oracle.client_library` in `settings.toml`; **[U]** the key and
  the pane are this spec's choice). Empty means thin. A folder means every
  Oracle connection of this Tabletist uses thick mode: the folder is given
  to ODPI-C once, before the first connect, and **only that folder is
  searched** **[V]**; a wrong folder fails with `DPI-1047` naming every path
  tried, and the connection says so. A change applies from the next
  Tabletist start (ODPI-C is initialised once per process).
- Without the cargo feature a build does not contain thick mode: with the
  setting filled, a connection fails with "This build of Tabletist has no
  thick mode. Build with the oracle-thick feature." The default
  `cargo build` pulls neither `oracle` nor `odpic-sys` nor a C compiler.
- `oracle::Connection` and `oracledb::Connection` have different value
  types, so each module (`oracle/thin.rs`, `oracle/thick.rs`) owns its
  row-to-`Value` conversion behind the same adapter trait.
- The first thick connect in a session took 2.3 s (cold load of the 58 MB
  library, probably Gatekeeper's first check); later ones 330 to 360 ms
  including the load, then 27 to 38 ms **[V]**.
- A locally built, ad-hoc-signed app has no library validation, so Oracle's
  differently signed dylibs load **[V]**. A notarized build would need the
  `disable-library-validation` entitlement: out of scope.
- macOS strips `DYLD_*` from hardened apps, so the setting names the folder
  and nothing relies on `DYLD_LIBRARY_PATH` or an rpath.

## The patched driver

`vendor/oracledb` is `oracledb` 26.0.0-beta.6 as published plus about 80
changed lines (`documents/plan/spike/oracledb-ring-cancel-nne.patch`; the
repository's `vendor/oracledb/VENDORED.md` is the record), in three parts,
each a defect of the published crate **[V]**:

1. **ring, not aws-lc:** rustls with `default-features = false` and the
   `ring` provider, and `rustls-native-certs` for the roots instead of
   `webpki_roots`. `cargo tree -i aws-lc-rs` prints nothing.
2. **`CancelHandle`:** see "Cancel".
3. **No panic on Native Network Encryption:** an `ErrorKind`, not `todo!()`.

Every call to `oracledb` stays inside `crates/tabletist-db/src/oracle/`, so
a beta bump touches one module. The workspace excludes `vendor/oracledb`
from fmt and clippy. The three changes are also for upstream
(`oracle/rust-oracledb`); that is not a dependency of this work. The beta
has no semver promise: the vendored copy is pinned by being in the tree.

## Cancel

- The driver has no cancel API, and every `Connection` call holds one mutex
  for its whole duration, so nothing else can run on a busy connection
  **[V]**.
- **v1 uses `CancelHandle`** (thin). The patch gives the socket a 100 ms
  read timeout, retried unless an `AtomicBool` is set or the user's
  `call_timeout` has passed; `cancel()` sets the flag; the read then
  returns `CallTimeoutExceeded` and the driver's own recovery (an
  INTERRUPT marker, a RESET, a wait) runs, the one `call_timeout` already
  used. The flag is cleared when the next request starts, so a stale cancel
  never hits the next call. `cancel_handle()` is taken once after connect,
  before the connection moves into `spawn_blocking`.
- **Measured [V]:** a runaway cartesian-join `count(*)` cancelled at 1.5 s
  returned after 1.51 s (at most one 100 ms slice of latency), the next
  query answered in 0.6 ms, a transaction opened before the cancel stayed
  open, `call_timeout` still worked (1.01 s for 1 s), and it needs no
  privilege.
- `CallTimeoutExceeded` is also what a real `call_timeout` returns: the
  adapter remembers which of the two it asked for and words the message
  accordingly ("Stopped" for a cancel, "Timed out after N s" for a limit).
- **The floor:** a cancel that gets no answer in **10 seconds**, or a
  connection that reports `DeadConnection` or `StreamOperation`, drops the
  session and reconnects, and the tab says: "The statement was stopped by
  closing the session; reconnected." The server rolls back what the
  dropped session had open.
- A cancel during a fast streaming fetch never blocks in a read, so the
  UI thread stops iterating and drops the `Cursor`. **[V]** A half-read
  cursor can be dropped and the connection is usable at once (240 us).
- Thick mode: `break_execution()` from another thread cancelled the same
  query in 1.51 s with `ORA-01013`, the connection reusable **[V]**.
- **Not verified:** cancel over TCPS (the slice logic reads through
  `rustls::StreamOwned`, which should keep partial state when a read times
  out, but nothing connected over TCPS). The patch dropped `set_call_timeout`'s
  write timeout (read timeout only).
- Not used: `ALTER SYSTEM CANCEL SQL` (needs `ALTER SYSTEM`; the app user
  got `ORA-01031` **[V]**; as SYSTEM it cancelled in about 1 s, and a late
  cancel left a stale `ORA-01013` on the next call once) and
  `KILL SESSION` (privilege too).

## Values

How each type is read and shown. Metadata comes from the cursor's
`Metadata::db_type()` and `data_type()` (a ready type string such as
`VARCHAR2(10)`). A NULL is `ValueWasNull` for a non-`Option` read, so every
read is an `Option`. All of this was run on 23.26 **[V]** with
`documents/plan/spike/types.rs`.

| Oracle type | Shown as | Trap |
| --- | --- | --- |
| `NUMBER`, `NUMBER(p,s)`, `INTEGER`, `FLOAT` | `OracleNumber`'s exact decimal text (`12345678901234567890123456789012345678`, `0.3333333333333333333333333333333333333333`) | Never through `f64`. `1e125` and `1e-130` print fully expanded (126 and 131 digits): the grid cuts long ones into scientific form (**[U]** the cut-off is decided in run 1) |
| `BINARY_DOUBLE`, `BINARY_FLOAT` | Shortest round-trip (`3.14159265358979`, `0.1`) | The driver prints `inf` and `NaN`; Oracle writes `Inf` and `Nan`: mapped |
| `VARCHAR2`, `NVARCHAR2`, `CHAR`, `NCHAR`, `LONG` | Exact UTF-8; `CHAR` keeps its blank padding; emoji round-trip | `''` is NULL on Oracle and comes back NULL |
| `DATE` | `2026-12-01 14:05:07`, a **moment without a zone** | Not a date: it has a time to the second. A year before 1 prints as `-100-01-01` from the driver: formatted by the app |
| `TIMESTAMP(n)` | `2026-12-01 14:05:07.123456` to the column's scale | The driver gives nanoseconds, 9 digits when non-zero (`.123456000`): trimmed to the scale |
| `TIMESTAMP WITH TIME ZONE` | **Thin: not faithful.** The value arrives in UTC and the original offset or region is gone (`+05:30` input reads `04:41:12.5Z`; `Europe/Amsterdam` reads `2025-12-31T23:00:00Z`). Thick keeps it (`2026-12-01 10:11:12.500000000 +05:30`) | Where the app builds the query (a table's rows) it selects `to_char(col, 'YYYY-MM-DD HH24:MI:SS.FF TZR')` so thin is faithful too. In the editor's free SQL, thin shows UTC and marks the column "UTC" |
| `TIMESTAMP WITH LOCAL TIME ZONE` | Converted to the session zone (`SESSIONTIMEZONE`) | Arrives as UTC from the driver |
| `INTERVAL DAY TO SECOND` | `+03 04:05:06.789000000` | The driver's `to_string()` is ISO (`P3DT4H5M6.789000000S`): converted |
| `INTERVAL YEAR TO MONTH` | `+12-05` | ISO from the driver: converted |
| `CLOB`, `NCLOB` | A prefix, with "load more" | Unless the statement is built with `fetch_lobs()`, **the whole LOB is read into memory with the row** (a 64 MB CLOB made RSS 261 MB). Every user query uses `fetch_lobs()`; the column is then `DB_TYPE_CLOB`, read as a `Lob` (100-byte prefix of 64 MB in 3.6 ms) |
| `BLOB` | Hex of a prefix, with "load more" | The same, with `fetch_lobs()` |
| `RAW`, `LONG RAW` | Upper-case hex (`DEADBEEF00FF`) | |
| `ROWID`, `UROWID` | `AAAR5HAAYAAAAANAAA` | |
| `JSON` (21c+) | Walked from the driver's tree | `JsonObject` is a `HashMap`, so key order is lost, and numbers are `OracleNumber`. App-built queries select `json_serialize(col returning clob)` for faithful text |
| `BOOLEAN` (23ai) | `true`, `false` | 23ai only |
| `VECTOR` (23ai) | A placeholder `(vector)` | `get::<String>` fails; its own formatter is not in v1 |
| `XMLTYPE`, object types, `SDO_GEOMETRY`, `BFILE` | A placeholder `(object)` | **[U]** not run in Phase 0 |

- A row of NULLs in every column reads cleanly **[V]**.
- The grid's date and time editors never apply in v1 (read-only), but the
  value kinds are set now so run 2 builds on them: `DATE` is a moment, not
  a date.
- A CHAR/VARCHAR2 column in the grid shows empty strings as NULL, and the
  website says so.

### Streaming and paging

- `conn.statement(sql)?.fetch_array_size(1000).prefetch_rows(1000).fetch_lobs().build()?.query(&[])`
  streamed 1,000,000 rows in 0.53 s (first row 0.25 to 1.0 ms), 1.5 s with
  the default array size, with RSS flat at 7 to 8 MB **[V]**.
- No `LIMIT`: `OFFSET n ROWS FETCH NEXT m ROWS ONLY` (12.1+, so every
  version we support). A page needs an `ORDER BY`; without a key a table is
  ordered by `ROWID` (a view has none and is ordered by the user's sort or
  not at all, and the page says paging of an unordered view may repeat or
  skip rows).
- Binds are `:1`, `:2`, never `?` **[K]**.
- A count is `SELECT COUNT(*)`; the sidebar's estimate comes from
  `ALL_TABLES.NUM_ROWS` and may be NULL or stale **[K]**.

## Names

- A bare name folds to upper case; a quoted name keeps its case **[K]**.
  The app writes a bare name only when it is a plain upper-case word that is
  not reserved, and at most 128 bytes (the driver's
  `max_identifier_length()`), else it quotes.
- A quoted identifier cannot contain a double quote **[V]** (the driver's
  `enquote_name` refuses it). Names come only from the catalog, where such
  a name cannot exist; a name the user types is checked where it is typed.
- Autocomplete offers names as stored (upper case) and matches the typed
  prefix without regard to case.
- Schemas are users. **All are shown**, Oracle-maintained ones (`SYS`,
  `SYSTEM`, `XDB`, `MDSYS`, about 40 on a fresh database) included: no
  setting hides them. The default schema is
  `SYS_CONTEXT('USERENV','CURRENT_SCHEMA')`.
- Large dictionaries (EBS, SAP) have tens of thousands of objects per
  schema: every catalog query names `OWNER = :1`, and none scans
  `ALL_OBJECTS` across schemas. **[U]** not measured on a large dictionary.
- The catalog is read through `ALL_*` views, which need only `CREATE
  SESSION` plus the grants the user has. `DBA_*` and `V$*` are never needed.

## DDL view

`DBMS_METADATA.GET_DDL(type, name, schema)` returns a CLOB. For another
user's object it needs `SELECT_CATALOG_ROLE`; without it ORA-31603. The
adapter then **falls back to a statement built from the catalog views**, as
`ddl.rs` does for the other engines, and the view says which it is. The
init scripts make a user without the role (`tabletist`) and one with it
(`tabletist_dba`) to test both. **[K]**, **[U]**: not run against
`DBMS_METADATA` in Phase 0.

## Scripts and the SQL editor

- **Statement end.** `;` ends a SQL statement and is **not** sent (ORA-00933
  or ORA-00911 if it is). A PL/SQL block (`DECLARE`, `BEGIN ... END;`, and
  `CREATE [OR REPLACE] PROCEDURE | FUNCTION | PACKAGE [BODY] | TRIGGER |
  TYPE [BODY]`) ends at a line holding only `/`, and the `;` after its
  `END` is part of it. `sql::statements` and `sql::statement_at` get a
  block-aware Oracle arm built on the tokenizer, so quotes and comments are
  respected. **[K]**
- **Tokenizer.** Strings `'...'` with `''`, no backslash escapes; `q'[...]'`,
  `q'{...}'`, `q'<...>'`, `q'!...!'` and `nq'...'`; `N'...'`; `--` and
  `/* */` (no nesting); `"..."` identifiers; `:name` and `:1` binds;
  identifier characters `$`, `#`.
- **SQL\*Plus commands** (`SET`, `SHOW`, `DESC`, `SPOOL`, `EXEC`, `PROMPT`,
  `@`, `@@`) are client commands: refused with "`{command}` is a SQL*Plus
  command, not SQL."
- **PL/SQL blocks** and every non-query are **refused** in v1 (Read-only
  is all there is). The splitter still reads them so the message names the
  statement.
- **Keywords and reserved words:** an Oracle list copied once from the 19c
  reference into source, as the others are. **[U]** The list is not yet
  written.
- **Formatter:** Oracle formats as PostgreSQL does for SQL; a block is left
  untouched.
- **Autocomplete:** catalog names in upper case, prefix matched without
  case.
- `EXPLAIN PLAN FOR`, `DESC`, `DBMS_OUTPUT` are not in v1.

## Read-only, and what Oracle does not fence

PostgreSQL, MySQL, SQLite and DuckDB keep read-only themselves. Oracle's
fence is weaker, and the spec says so rather than promise what it cannot
**[K]**:

- `SET TRANSACTION READ ONLY` as a transaction's first statement makes DML
  fail with ORA-01456, and the adapter opens every read with it and rolls
  back.
- **DDL is not stopped by it.** DDL commits implicitly before and after it
  runs, which ends the read-only transaction.
- **A function declared `PRAGMA AUTONOMOUS_TRANSACTION` called from a
  `SELECT` can write and commit** in its own transaction.

So the **app refuses every non-query itself, before the server sees it**:
in Read-only mode the adapter classifies each statement (sqlparser's
`OracleDialect`, and the app's own tokenizer for PL/SQL heads and SQL*Plus
commands) and sends only a `SELECT` or a `WITH ... SELECT` (a `FOR UPDATE`
is refused too: it locks). Anything it cannot classify is refused
("text it cannot read included", as `agent.rs` already holds). The dialog's
note: "Oracle connections open read-only in this version." The Connections
and security pages say: a truly read-only Oracle connection needs a
database user with only `SELECT` grants, because a function in a query can
still write.

## Agents

Off or Read, as Files has:

- Access, rows per answer and statement timeout work as for the others.
  **Tables** (hidden) and **Masked columns** are **not** on an Oracle form,
  and a rule from `settings.toml`, `connections.toml` or the
  administrator's policy that hides or masks anything on an Oracle
  connection **refuses every agent read** with a reason, as
  `Refusal::NotKeptOnFiles` does: v1 has no plan reading to enforce them
  by (`EXPLAIN PLAN` writes `PLAN_TABLE`; `V$SQL_PLAN` needs a privilege).
- Statements are read with sqlparser's `OracleDialect`, binds `:1`. A read
  that does not parse is refused, which is safe but refuses some honest
  reads. **[V]** 44 of 53 shapes parse; the refused (8 distinct shapes):
  `CONNECT BY ... ORDER SIBLINGS BY`, `AS OF TIMESTAMP`, `MODEL`,
  `PIVOT XML`, `WITH FUNCTION`, `KEEP (DENSE_RANK ...)`, `EXPLAIN PLAN FOR`,
  an anonymous PL/SQL block. `KEEP (DENSE_RANK ...)` and `SIBLINGS` are
  common in reporting SQL.
- Refused: calls of `DBMS_*`, `UTL_*` (`UTL_HTTP`, `UTL_FILE`, `UTL_SMTP`),
  `SYS.*` packages, `DBMS_LOCK.SLEEP`, `DBMS_PIPE`, `HTTPURITYPE`, and every
  user-defined function (autonomous transactions), by name. **[U]** The
  allow-list is run 1's to write, against the parser's tree.
- Agents are told the engine is Oracle.
- A new Oracle connection starts with agents **Off** (every other type but
  Files does).

## The list

Under the name: "Oracle · 23.26" once known (else "Oracle"); in the middle
`host:1521/FREEPDB1` (or `ALIAS` for a TNS alias, `host:1521 · SID ORCL`
for a SID); where TLS and SSH go, "Read-only". Omarchy:
`oracle · localhost:1521/FREEPDB1 · read-only`.

## Accessibility

- Type stays a radio group named "Type"; **Connect with** is one named
  "Connect with".
- **Advanced** is a button with its expanded state, named with its title
  and summary, opened by Enter or Space (the Reading CSV row's behaviour).

## What v1 does not do

- No editing, insert, delete, DDL action or Write-mode script. A save is
  not offered.
- No SYSDBA, SYSOPER or other administrative role.
- No Native Network Encryption in thin mode; no `cwallet.sso`, Kerberos,
  RADIUS, OS authentication, proxy authentication.
- No 11g or 12c goal (the thin driver needs 12.1, tests are 23ai only).
- No hidden tables or masked columns for agents.
- No `DBMS_OUTPUT`, no `EXPLAIN PLAN` view, no program units (packages,
  procedures, triggers, types) in the sidebar, no database links browsing.
- No Easy Connect Plus options in the form (a pasted string is not read).
- No PL/SQL formatter.
- No CI, release, packaging or notarization: local use only.
- Not checked on Linux, Windows or macOS x86_64: nothing was built there.

## Measured, and not

**Measured in Phase 0 (macOS arm64, docker Oracle Free 23.26.3.0.0 over
plain TCP, OrbStack):** the unpatched crate pulls aws-lc and
`webpki_roots`, has no cancel and panics on NNE; the patched copy has none
of the three; Easy Connect (three spellings) and a descriptor with
`SERVICE_NAME` or `SID` connect in 57 to 93 ms; every type in the table
reads as listed; 1M rows stream in 0.53 s at flat memory; `CancelHandle`
cancels in 1.51 s and leaves the connection usable; errors carry
`ORA-01017`, `00942`, `00900`, `00936`, `01476` and `00054` structurally,
with `offset()`; sqlparser's `OracleDialect` parses 44 of 53 shapes; thick
mode connects (27 to 38 ms warm), keeps the TSTZ offset, breaks a query in
1.51 s and connects to an NNE-required server; an Instant Client for macOS
arm64 (23.26.3.0.0, Basic Light 66.6 MB) is a public download and works with
`oracle` 0.6.3; the library lookup order of ODPI-C.

**Not measured:** TCPS to any server, a private CA, an `ewallet.pem`
wallet, a TNS alias, an SSH tunnel to Oracle (0.2, 0.4); any build outside
macOS arm64 (0.3); 19c, 21c, 12c, 11g (the tests ran on one 26ai Free
container; the 19c minimum is the owner's decision, not a tested floor);
`DBMS_METADATA` and its fallback; a large dictionary; `XMLTYPE`, object
types, `BFILE`; `cwallet.sso` and Kerberos in thick mode; a cancel over
TCPS; the CI cost (out of scope); binary size beyond the spike's 3.2 MB
rows-only binary; the behaviour of `RAC`, `SCAN` names or listeners with
`ssl_server_dn_match` against a real certificate.

## Tests

- `crates/tabletist-db/tests/oracle.rs`, skipped with "skipped" without
  `TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1`
  (`docker compose up -d --wait oracle`), in the shape of
  `tests/postgres.rs`. The Bookshop is made from `compose/oracle-init/`
  and `fixtures.rs`. A test that expects what only 23ai does (`BOOLEAN`,
  `JSON`, `VECTOR`) asks the server's version.
- The cross-engine suites (`tests/agent.rs`, `tests/ddl.rs`,
  `tests/export.rs`, `tests/lookup.rs`) get an Oracle arm.
- Unit tests, no server: the dialect's SQL text, the URL parser, the
  splitter, the tokenizer, the value formatters (number cut-off, TSTZ,
  intervals), the error mapping.
- Headless UI tests in `src/ui/oracle_tests.rs`: the form's fields, the
  Advanced row, save and reload, a pasted URL, version 11 written only with
  an Oracle entry, the fixed read-only box, the list rows. Translations:
  `assets/i18n/update.sh`.
- A runaway query for the cancel test is a computation (a cartesian join of
  two `connect by` row sources); `dbms_session.sleep` is not granted to the
  app user and `connect by level < 1e12` alone stops at `ORA-30009` **[V]**.
- Every commit passes the four checks in `AGENTS.md`.
