# DuckDB snapshots in standalone profiles

Status: approved 2026-12-31, with the changes below. It follows
[the standalone command line](2026-12-24-standalone-cli-design.md), which
refused `engine = "duckdb"` with the Files engine.

## What it is

`engine = "duckdb"` serves one native `.duckdb` file an administrator
holds, read-only, in `tabletist-cli` and `tabletist --standalone`. It is
not a Files connection: `tabletist_db::snapshot` opens it, and shares with
Files only how values are read. There is no new `Driver` or `Dialect`: the
spec a policy rule matches is a Files connection's of that one file.

## Who is trusted

The administrator who puts the file there is trusted not to attack
Tabletist, and the file is held to the walk of a SQLite snapshot. SQL the
file holds is still never run: views, macros and generated columns are
left out. The program that asks is not trusted at all.

## Layers

1. **The file.** Ends in `.duckdb`, the trusted walk, DuckDB's header, no
   encryption, none of `.wal`, `.wal.checkpoint`, `.wal.recovery`. After
   DuckDB has it open the walk and the three names are checked again. The
   second walk does not open the file: closing it would let go of the
   POSIX lock DuckDB holds. On macOS the file's own access control list is
   therefore read by the first walk alone. Windows keeps its pins.
2. **The statement.** `agent::check_read`, then a list of what is known:
   the statement is written again from the syntax tree, each name by the
   catalog's spelling, each column with its table. DuckDB never sees the
   caller's text, so a difference between its parser and sqlparser is of
   no use.
3. **The session.** In memory, the file attached read-only, no external
   access, no extension, no proxy, no temporary folder, 512 MiB, two
   threads, then the configuration locked and read back. Every read is in
   a read-only transaction that is rolled back. By itself this refuses
   files, addresses, extensions, settings and writes to the snapshot. It
   does not refuse `DETACH`, `ATTACH ':memory:'`, a table made in memory,
   or attaching the snapshot's own file again, to write too: layer 2 alone
   keeps those from DuckDB. Under it, the file is the administrator's and
   the system lets the program only read it.
4. **The answer.** Rows, time and bytes are bounded, and DuckDB's own
   words are replaced by a sentence for their kind.

## Decisions

| | |
|---|---|
| Hidden and masked | As on Files: any rule refuses all SQL, publications too. Discovery is filtered |
| Publications | Checked by the same list when the profile is read: one that could never run is `profile_invalid` |
| Defaults, comments, enum labels | Not described: they hold SQL or data of the file's author |
| Decimal parameters | Refused, as on Files |
| Subqueries, `WITH`, windows, JSON, lists | Left out until someone needs them |

## Limits known

- The 512 MiB are DuckDB's buffers, not the whole process.
- Two sessions of one process on one file share its POSIX locks: the walk
  before the second lets go of the first's. A command opens one, and only
  an administrator could write the file.
