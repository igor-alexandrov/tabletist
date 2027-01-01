---
title: Proposed changes
description: Let scripts and coding agents propose changes to the rows of tables you choose, and approve or reject each one in Tabletist before anything is written.
---

A coding agent or a script can propose a change to a table's rows with
the [`tabletist` command line](/command-line/#propose-a-change).
Tabletist reads the rows it would change, keeps the proposal, and shows
it to you. Nothing is written until you approve it in Tabletist, and
nothing but you approves it: there is no command, option, rule, file or
MCP tool that does.

Proposals are off on every connection until you let programs propose on
it. A connection at **Read** for programs reads; it proposes nothing
until you choose the tables and operations below.

## Let programs propose

A connection takes proposals when all of these are true:

- programmatic access is on, and the connection is at **Read** for
  programs ([Access levels](/agents/#access-levels));
- the connection is writable: **Open read-only** is off, and no
  [administrator's rule](/administrator-policy/) makes it
  read-only or forbids proposals;
- its environment is **Local**, **Dev** or **Staging**: never
  **Production**, and never a connection with no environment;
- it is PostgreSQL, MySQL, MariaDB or SQLite: Files, BigQuery, Redis and
  ClickHouse take none;
- the system keyring answers: what you let programs do is kept in the
  [approval record](/agents/#the-approval-record), and without
  a keyring proposals are off.

To let programs propose, open the connection's settings, and in
**Agents**, under **Proposed changes**, tick **Let programs propose
changes to these tables**. **Add table** adds a table by its
`schema.table` name; tick the operations programs may propose on it:
insert, update, delete. **Rows per proposal**, **Waiting at once** and
**Expires after, minutes** set its limits. When you save, Tabletist shows
**Let programs propose changes to these tables**: the connection, where it
reaches, its environment, whether it is writable, what it hides and
masks, each table with its operations, and the limits. Only **Let
programs propose** there lets them.

Nothing else lets them. A `connections.toml` that asks for proposals,
written by you or by a program, is held until you confirm that same
dialog: **Keep all** and **Keep** in
[Review programmatic access](/agents/#review-programmatic-access)
do not keep it. A connection that changes after you confirmed (its
target, its level, what it hides or masks, its environment, or its read
only state) takes no proposal until you confirm again.

| Limit | Default | At most |
| --- | --- | --- |
| Rows per proposal | 100 | 100 |
| Bytes of one proposal's values and of the rows it reads | 256 kB | 1 MB |
| Waiting at once on the connection | 10 | 10 |
| Expires after | 15 minutes | 60 minutes, and at least 1 |

All connections together hold at most 50 waiting proposals.

## What a program can propose

One table, one transaction, and only the operations you ticked for that
table. Either keyed changes:

- `update`: one row by its primary key, and the columns to set;
- `delete`: one row by its primary key;
- `insert`: one row, every column of the table named, on a table whose
  columns are all integer or text;

up to 100 of them, one per key. Or one statement:

| Statement | Taken |
| --- | --- |
| `INSERT` | `INSERT INTO t (every column) VALUES (…), (…)`, on a table whose columns are all integer or text |
| `UPDATE` | `UPDATE t SET c = v, … WHERE p`: `c` an integer or text column, not of the key |
| `DELETE` | `DELETE FROM t WHERE p` |
| A value `v` in `SET` or `VALUES` | A placeholder, `$1` on PostgreSQL and `?` on MySQL, MariaDB and SQLite, or `NULL` |
| A condition `p` | `AND`, `OR`, `NOT` and parentheses over `c = ?` (and `<>`, `!=`, `<`, `<=`, `>`, `>=`), `c IS [NOT] NULL`, `c [NOT] IN (?, …)` with at most 100 values, `c [NOT] BETWEEN ? AND ?`, where `c` is an integer or text column of the table |

A condition compares only with placeholders: `phone = NULL` is refused,
and `phone IS NULL` says it. On MySQL and MariaDB a `NOT` before a
condition takes it in parentheses, `NOT (id = ?)`: a server with
`HIGH_NOT_PRECEDENCE` reads `NOT id = ?` as `(NOT id) = ?`, so it is
refused. `id NOT IN (…)` and `id NOT BETWEEN … AND …` are taken as they
are.

Anything else is refused `invalid_statement`, with nothing written: a
literal value written into the statement, a function, a cast, a
subquery, a join, `WITH`, `RETURNING`, `ORDER BY`, `LIMIT`, `ON
CONFLICT`, `ON DUPLICATE KEY`, a comment, two statements, an `UPDATE` or
`DELETE` with no `WHERE`. A statement is at most 20 kB with 100 values.

Each value is read as its column's type, exactly: a JSON integer within
the column's range for an integer column, a JSON string for a text
column, or `null` where the column takes `NULL`. A number for a text
column, or a string for an integer one, is refused `not_allowed`.
Nothing is converted, rounded or trimmed.

The table must be an ordinary table with a primary key of integer
columns, and every column of a type Tabletist reads and compares
exactly:

| Engine | Column types |
| --- | --- |
| PostgreSQL | `smallint`, `integer`, `bigint`, `text`, `varchar(n)`, `numeric(p,s)`, `date`, `timestamp` without time zone, `boolean` |
| MySQL, MariaDB | signed `TINYINT` to `BIGINT`, `VARCHAR`, `TEXT`, `DECIMAL(p,s)`, `DATE`, `DATETIME` without fractions |
| SQLite | `INTEGER`, `TEXT`, `NUMERIC(p,s)` and `DATETIME`, compared as stored |

A proposal writes and filters on integer and text columns only; the rest
are shown and compared, never written.

### Tables that take no proposal

A proposal changes the rows it names and nothing else. Tabletist refuses,
`side_effects`, a table where saving could do more:

- a trigger, enabled or not, or a PostgreSQL rule or row-level security;
- a view, or a foreign, partitioned, partition, inherited, virtual or
  shadow table; on MySQL and MariaDB a table that is not InnoDB, or is
  system-versioned;
- a generated column, an identity column `GENERATED ALWAYS`, MySQL's `ON
  UPDATE CURRENT_TIMESTAMP`; for an insert, MySQL's and MariaDB's
  `AUTO_INCREMENT` and SQLite's `AUTOINCREMENT`, whose counters an insert
  writes too;
- a delete where another table references this one `ON DELETE CASCADE`,
  `SET NULL` or `SET DEFAULT`, and an update of a column referenced with
  an `ON UPDATE` action;
- on PostgreSQL, any check constraint, and an index expression, partial
  index, exclusion constraint, type, domain, collation or operator that
  is not PostgreSQL's own;
- on MySQL and MariaDB, a check constraint that calls anything but
  MySQL's built-in functions of values, and a functional index;
- on SQLite, an expression or partial index, foreign keys turned off
  (`PRAGMA foreign_keys`), checks ignored (`PRAGMA
  ignore_check_constraints`), or `journal_mode` `OFF` or `MEMORY`.

What the database user cannot see cannot be ruled out. On MySQL and
MariaDB every proposal, whatever its operation, needs the user to hold
`PROCESS`, which lists the table and every reference to it, and
`TRIGGER` granted to the user itself (on the table, its database or
everything; not through a role), which shows its triggers. On a MySQL
server with partial revokes on (`partial_revokes`), a grant on
everything may have been revoked on one database and still be listed,
so there only `TRIGGER` granted on the table or its database counts.
Without either the proposal is refused `metadata_not_visible`, and
nothing is kept. A Compose-style user, with `ALL` on its own database, holds
`TRIGGER` there but not `PROCESS`, and so proposes nothing on MySQL or
MariaDB until it is granted `PROCESS`. On PostgreSQL an operation the user has no privilege for is
`not_allowed`. A hidden table is `table_hidden`; a table with a masked
column takes no proposal.

## Review a proposal

A proposal never takes the keyboard or raises the window. The
connection's **Agents** tab counts what waits, as **Agents (1
waiting)**, and **Proposals** lists them: the table, the operation, how
many rows, the time left, and who sent it. "Sent by a program through
the command line" names the program and project it says it is:
Tabletist cannot check either.

Opening one shows its review:

- **Where it writes**: the connection, its engine, the database, schema
  and table, its environment, and the user it writes as.
- **Reason, in the program's words**: quoted, never as Tabletist's.
- **As sent**: the statement exactly as the program sent it, each value
  with the column it stands for, or the keyed changes. The statement
  itself never runs.
- **Rows**: each row it changes, every column before and, for an update,
  after. A changed value says so in words as well as in colour.
- **What will run, in one transaction**: every statement Tabletist will
  send, in order, each placeholder with its value. Nothing is written
  into the SQL.

Approving takes two acts: tick **I have checked the 2 rows above** (it
names the proposal's count), then click **Approve and save**. Approve works a second after the review last
changed, and any change unticks the box. Neither has the keyboard when
the review opens, Enter presses neither, and no key in the keymap
approves: Space presses the control you moved the keyboard to. **Reject**
is beside them.

**Show the changes programs proposed**:look[ (Cmd+Option+Shift+P on macOS, Ctrl+Alt+Shift+P on Windows and Linux, `:proposals` or `p` in the Agents tab in the Omarchy look)]{all}:look[ (:key[Mod+Alt+Shift+P])]{mac win linux}:look[ (`:proposals`, or `p` in the Agents tab)]{omarchy}
opens the list. In the Omarchy look the Agents tab names the key at its
foot while a change waits, also with no agent connected. In a review, Space
presses the box, **Approve and save** or **Reject**, whichever has the
keyboard, and Esc closes the confirmation of what programs may propose.

## What approving does

Approving writes the plan you reviewed, and only that one: Tabletist
checks its digest. A second click, another window or a repeat does
nothing.

No session that can write is open while a proposal waits for you: the
rows you review are read in a read-only transaction on a session of its
own, closed once they are read.

The statement as sent never runs. When you approve, Tabletist opens a
session with the connection's login (a connection that asks for its
password each time takes no proposal), and in one transaction:

1. takes its lock: on PostgreSQL the table's, which every other writer
   of the table waits for while reads go on; on MySQL and MariaDB the
   table's definition, then each row and range of keys as it reads
   them, so another writer waits only where it meets those; on SQLite
   the file's, which every other writer of the file waits for;
2. checks the table is the one reviewed: the same table, columns, keys,
   triggers and references, on the same server and database;
3. reads the rows again, as of now, and compares every column with what
   you reviewed (for an insert, that its keys are still free);
4. writes each row by its key, each statement changing exactly one row;
5. reads each row back, and checks it holds what was reviewed;
6. commits.

Any difference rolls back everything: the proposal is `stale`, and
nothing is written. A wait for a lock is at most 5 seconds; on
PostgreSQL a statement is at most 30 seconds; the whole write, from
taking its turn to `COMMIT`, is at most 60, past which Tabletist cancels
it at the database and it rolls back as `timeout`. Nothing is ever tried
again.

Lowering what programs may do (turning a table or operation off, the
connection's level down, its target, environment or read-only state
changed, programmatic access off, the connection deleted, an
administrator's rule) revokes every waiting proposal of it at once. One
already being saved is checked again as it starts, before its first
change and as `COMMIT` is about to be sent: up to then it rolls back as
`revoked`, or as `expired` where its time ran out while it was saved.
That last check, just before `COMMIT` is sent, is the point of no
return: once it passes, nothing stops the write, and the review says it
was already being saved.

## How it ends

The program asks with `tabletist proposal`, and the review says the
same:

| Status | In Tabletist | What it means |
| --- | --- | --- |
| `pending` | Waits for you | Nothing written yet |
| `executing`, `committing` | Saving…, Committing… | Approved, being saved |
| `committed` | Saved | Written, the rows counted |
| `rejected` | Rejected | You rejected it. Nothing written |
| `expired` | Expired | Its time ran out before it was saved: not approved in time, or approved and still being written when it ran out. Nothing written |
| `revoked` | Revoked | What programs may do changed. Nothing written |
| `stale` | Not saved: changed since | The rows or the table differed. Rolled back, nothing written |
| `failed` | Not saved: failed | It was cancelled, ran out of time, could not open its session or have its lock, or the database refused it. Nothing written, rolled back where a transaction had begun |
| `uncertain` | May have been saved | It passed the check before `COMMIT`, and no answer came. It may have been written. Tabletist never sends it again: read the table to know |

A stale proposal offers no way to overwrite what changed: the program
reads the rows again and proposes anew if you still want it.

Tabletist keeps proposals in memory only. A finished one is kept for an
hour, at most 500 of them. Where the
[background service](/command-line/#the-background-service) runs, it holds
them, also with every window closed, until it is stopped: open Tabletist to
review them. After Tabletist, or the service, restarts it knows none:
`tabletist proposal` answers `unknown_proposal`, nothing waits, and
nothing is sent again. A program is told of a proposal only while the
connection is as it was when the proposal was made, and its table can
still be seen.

### When the answer is lost

`tabletist propose` can end without its answer. The connection to
Tabletist can break, someone can press Ctrl+C, or the answer cannot be
written. The proposal may already be waiting by then, under an id the
program was never told. The command says so where it can, and asks for a
person to check. A command that was killed says nothing.

Do not send it again to find out. Tabletist does not compare proposals, so
the same change sent twice is two proposals, and you could approve both.

Open the list with **Show the changes programs proposed**, from any
connection. It holds the proposals of all of them. If the proposal is
there, approve or reject it like any other.

If it is not there, that does not prove it never arrived. Tabletist
forgets a finished proposal after an hour, and every proposal when it
restarts. An entry in the [log of calls](/agents/#the-log) shows that a
proposal was taken, but a missing entry proves nothing. An entry can fail
to be written, and old ones are deleted. Read the rows, then decide
whether the program should propose the change again.

This is not `uncertain`. An `uncertain` proposal was approved and may have
been saved. One whose answer was lost writes nothing until you approve it.

A lost answer to `tabletist proposal <id>` changes nothing, because that
command only reads. A program should not repeat it by itself. Run it again
when you want to know.

## Privacy and history

The review shows you the SQL, the values, the rows and the program's
words. Nothing else keeps them. The [log of calls](/agents/#the-log)
records each proposal and each change of its status under `proposal`,
with counts, the status and its code, never its SQL, values, keys, rows,
reason, or table and column names. Your SQL history keeps "Approved a
proposed change (2 rows)", and no more. A program is told a database's
error code, never its words.

## What it protects against

Proposals keep a program from writing what you have not seen. A grant is
kept in the approval record, anchored in the keyring, so a program that
can write Tabletist's files but not your keyring can ask for proposals
but cannot let itself make them.

It does not protect against a program that runs as you with all your
rights: such a program can use your keyring and your saved passwords
itself ([What it protects against](/agents/#what-it-protects-against)).
It cannot stop the database user, or anyone else, from changing the
table between your review and saving: Tabletist finds a change it can
see and writes nothing. A row deleted and inserted again with the same
key and every value the same reads as unchanged, and is written: it is
the state you reviewed. On PostgreSQL two servers can share a database's
id, so the host, port, user and database tell them apart; on MariaDB the
server's id is the operator's to set and may repeat.

On SQLite the file is known by its device and inode (on Windows, its
volume and file index), compared as Tabletist opens it and again under
the write's lock, and any change to its schema makes every waiting
proposal of it stale. Tabletist does not hold the file's identity open:
a new file that comes to have the same inode at the same path reads as
the same file, and is then compared table and rows; a file renamed or
replaced after the last check and before `COMMIT` is committed to the
file Tabletist has open, which SQLite refuses where it can.
