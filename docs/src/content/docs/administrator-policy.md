---
title: The administrator's policy
description: The limits an administrator sets in managed.toml for everyone on the computer, for agents and for each connection.
---

An administrator can set limits that nobody else on the computer can
raise, in `managed.toml`. It is kept where only an administrator can
write, and no variable moves it:

| System | File |
| --- | --- |
| Linux | `/etc/tabletist/managed.toml` |
| macOS | `/Library/Application Support/Tabletist/managed.toml` |
| Windows | The app reads none yet. The [standalone command line](/standalone-command-line/#the-administrators-policy) reads its own, `C:\ProgramData\Tabletist\Standalone\managed.toml` |

The file is a floor under your own settings. Each of its limits is
combined with yours, and the stricter one is in force. Nothing in
`settings.toml` or `connections.toml` can lift it, and nothing of it is
written into them: when a rule is removed, you have your own settings
back. A coding agent runs as you and can edit your files, so this is the
one limit it cannot undo, as long as it cannot act as an administrator.
What it says of agents holds for the
[command line](/command-line/) too: its commands have an
agent's rights, whoever runs them.

```toml
version = 1

[agents]
allowed = true           # false: agents cannot be turned on
log_days_min = 90        # the log of agents' calls keeps a call at least this long

[[rules]]
name = "Bookshop production"
match = { driver = "postgres", host = "db.example.com", database = "bookshop_*" }
read_only = true
access_max = "read"
rows_max = 500
timeout_max_secs = 10
hidden = ["customers"]
masked = ["orders.email"]

[[rules]]
name = "Analytics replica"
match = { driver = "postgres", host = "replica.example.com" }
visible_only = ["books", "authors", "orders"]

[[rules]]
name = "Shared files"
match = { driver = "sqlite", path = "/srv/shared/*.db" }
access_max = "off"
```

| Key | Values | Without it |
| --- | --- | --- |
| `version` | `1` | Required |
| `agents.allowed` | `true`, `false` | `true` |
| `agents.unmatched` | `"off"`: agents are Off on a connection no rule matches. `"as_set"`: such a connection is as you set it | `"off"` when the file has a rule, `"as_set"` when it has none |
| `agents.log_days_min` | 1 to 3650 | No least |
| `rules[].name` | Text | Required |
| `rules[].match` | `driver`, `host`, `port`, `database`, `path`, each optional, at least one | Required |
| `rules[].read_only` | `true`: your own sessions on the connection are read-only | As the connection's box says |
| `rules[].access_max` | `"off"`, `"published"`, `"read"`. `"published"` lowers Read to [Published queries](/agents/#access-levels): programs run only the queries the person published there | No ceiling |
| `rules[].rows_max` | 1 to 5000 | No ceiling |
| `rules[].timeout_max_secs` | 1 to 60 | No ceiling |
| `rules[].hidden` | Tables agents may not read, named as in `connections.toml`: `customers`, or `sales.customers` | Nothing hidden |
| `rules[].visible_only` | The only tables agents may read, named the same way. Not in a rule that has `hidden` | Every table |
| `rules[].masked` | Columns whose values agents get as `•••`: `orders.email`, or `sales.orders.email` | Nothing masked |
| `rules[].proposals` | `false`: programs may not [propose changes](/proposed-changes/) on the connection. `true` is refused: a policy can forbid proposals, never allow them | As the person set it |
| `rules[].proposal_rows_max` | 1 to 100: the most rows one proposal may change | No ceiling |
| `rules[].proposal_pending_max` | 1 to 10: the most proposals waiting at once on the connection | No ceiling |
| `rules[].redis_access_max` | `"off"`, `"names"`, `"values"`: the most programs may read of a Redis connection's [keys](/connections/#let-programs-read-keys) | No ceiling |
| `rules[].redis_prefixes` | The only key prefixes programs may read, written as [in `connections.toml`](/connections-file/#keys-for-programs). `[]` is none | As the person set them |
| `rules[].redis_keys_max` | 1 to 1000: the most keys of a page | No ceiling |
| `rules[].redis_elements_max` | 1 to 500: the most elements of a preview | No ceiling |
| `rules[].redis_bytes_max` | 1 to 131072: the most bytes of a preview | No ceiling |
| `rules[].redis_steps_max` | 1 to 1000: the most `SCAN` steps of one call | No ceiling |

A rule matches a connection by what it reaches. Each key in `match` must
match, and `*` in it stands for any run of characters. `host` is compared
without regard to case, and through an SSH tunnel it is the database's
host. `path` is a SQLite file's. On a Files connection it matches any
path the connection reads: its folder, or a file the pattern names
directly in it, such as `/srv/exports/*.csv`; for a list of files, any
one of them, or the folder it is in. A
[DuckDB snapshot](/standalone-command-line/#duckdb-snapshots) of a
standalone profile is matched as a Files connection of its one file. In `path`, `~` is your home folder.
A connection's path is compared after its `.` and `..` are taken out,
so `/home/ada/../../srv/exports` counts as `/srv/exports`; a link is not
followed. `driver` is `postgres`, `mysql`, `sqlite`, `bigquery`, `files`,
`redis` or `clickhouse`. A key
the connection has no use for, such as `path` on PostgreSQL, does not
match. Every rule that
matches a connection applies. A Files or BigQuery connection can hide
no table and mask no column: while a rule that matches one has `hidden`,
`visible_only` or `masked`, agents may not query it, and on BigQuery not
list or describe it either. Of a Files connection they are still told the
other tables, with no default and no value an `ENUM` lists. Left out too
are the views of a `.duckdb` file or an attached connection, and all of an
attached PostgreSQL or MySQL connection: what a view reads is not known
there.

A rule's tables and columns apply beside your own. A table is visible
to agents only if your Tables setting and every matching rule let it be
seen, so two `visible_only` lists leave the tables both name. A column
is masked if you or any matching rule masks it. A view over a hidden
table is hidden with it, as with your own.

Proposals go with **Read** alone. A rule that lowers a connection to
**Published queries** or **Off**, makes it read-only with `read_only`,
or says `proposals = false` leaves programs nothing to propose there, and
what waits on it is revoked at once. With `agents.allowed = false`, an
unreadable file, or `agents.unmatched = "off"` and no rule matching,
there are none either. Nothing in the file lets programs propose: only
the person's own confirmation in Tabletist does.

### Redis keys

```toml
[[rules]]
name = "Shared cache"
match = { driver = "redis", host = "cache.example.com" }
redis_access_max = "names"
redis_prefixes = ["session:", "cart:"]
redis_keys_max = 200
timeout_max_secs = 5
```

:::caution
Update every Tabletist on the computer before you write a `redis_` key.
An older one does not know the keys and cannot read the file, so it turns
agents off and makes every connection read-only until it is updated.
:::

Programs read a key only where the person's prefixes and those of every
matching rule cover it. A rule can only take away: with `session:` here
and `session:eu:` in the connection, programs read `session:eu:`. The
person confirms what is left, and lifting the rule later gives programs
nothing more until they confirm again.

`rows_max` also bounds the keys of a page, and `timeout_max_secs` a call.
A rule with `access_max` below `"read"`, or with `hidden`, `visible_only`
or `masked`, lets programs read no key at all of a Redis connection it
matches: it allows no free reading, or guards what a key does not have.
A rule that says none of this sets no ceiling on Redis.

### ClickHouse connections

A rule can match a [ClickHouse](/connections/#clickhouse) connection by
`driver`, `host`, `port` and `database`. `rows_max` and `timeout_max_secs`
hold there as elsewhere. An `access_max` below `"read"` closes the connection
to programs, as nothing is published on it. So does a rule with `hidden`,
`visible_only` or `masked`, which cannot be kept there: programs are refused
everything on the connection, and are not told what the rule names. An older Tabletist does not know the word `clickhouse`
and refuses the policy: update every Tabletist on the computer before you
write it.

### What programs are told

An entry in `hidden` or `masked` that names nothing in the database
closes the connection to agents, as yours does: a table that was
renamed is hidden by nothing under its new name. A rule may match
several databases, and each must have what it names. An entry in
`visible_only` that names nothing hides more, and stops nothing.

When a rule is why an agent is refused, it is told so, with the same
code as for your own settings: "customers is hidden for agents by your
administrator's policy.", or, for a stale entry, "Agents may not use
this connection until your administrator's policy is fixed.", which
names no entry. `list_connections` gives each rule's entries apart from
yours, under `administrator`, without the rule's name.

The file is read when Tabletist starts. The connection editor and
Settings show your own settings, not the administrator's limits, but for
a Redis connection's keys, where the editor says what the policy leaves.

The [standalone command line](/standalone-command-line/)
reads the Linux or macOS file too, at each command, and matches its rules
against the profile's connections as the app matches them against yours.
It reads it more strictly still: the file and every folder on its way must
be root's, with no link and nothing writable by another user, and a file
that is not, or cannot be read, or does not parse, forbids every
connection (`administrator_forbids`) rather than making them read-only.
`log_days_min` raises the audit log's retention there.

On Windows it reads a file of its own, in the same format, in the
standalone folder. That one must be there, if only with `version = 1`, and
it limits standalone mode alone: **the Windows app enforces no
administrator's policy**.

Tabletist reads the file strictly. A key it does not know, a value a key
cannot have, or a version other than 1 makes the whole file unreadable,
and then, until it is mended, agents are off and every connection is
read-only. Tabletist says so under the top of the window, with the line,
and never repeats a value written on it. A file that is not there is no
policy, except for the standalone command line on Windows.
