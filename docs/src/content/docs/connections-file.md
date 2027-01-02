---
title: The connections file
description: Every key of a saved connection in connections.toml, an example, and agent access changed outside Tabletist.
---

Saved connections are kept in `connections.toml`, one `[[connections]]`
table for each. This page shows an example and every key, how Tabletist
reads the file and what it does with one it cannot read, and how it
takes agent access changed outside Tabletist.

```toml
version = 3

[[connections]]
id          = "6a0c1f0e-5a52-4b7b-9c56-3f0c8f2f7a11"
name        = "Bookshop production"
environment = "production"
read_only   = true
password    = "keyring"
ssh_secret  = "ask"
driver      = "postgres"
host        = "db.example.com"
port        = 5432
user        = "app"
database    = "bookshop_production"
tls         = "verify-full"
ca_file     = "/etc/ssl/bookshop-ca.pem"

[connections.ssh]
host = "bastion.example.com"
port = 2222
user = "deploy"
auth = "key-file"
key  = "/home/ada/.ssh/id_ed25519"

[[connections]]
name        = "Bookshop on disk"
environment = "local"
driver      = "sqlite"
sqlite_path = "/home/ada/bookshop.db"
```

A Files connection names its folder, or its files, in a
`[connections.source]` table of its own, a path under your home folder
written with `~`:

```toml
[[connections]]
id          = "c2f1a9d4-1b7e-4f31-8e0a-5d4e2b9c7a10"
name        = "Bookshop exports"
environment = "local"
read_only   = true
driver      = "files"

[connections.source]
folder = "~/Data/bookshop-exports"
```

`files = ["~/Data/bookshop-exports/orders.csv", "…"]` takes the place of
`folder` for a list of files. A source has one of the two, and only a
Files connection has one. A file that holds a Files connection says
`version = 7`.

| Key | Values | Without it |
| --- | --- | --- |
| `id` | Any text that no other connection has | Tabletist gives the connection one at the next start |
| `name` | Text | Required |
| `group` | Text: the group the picker lists the connection under. A file that holds one says `version = 9` | The picker's own: a name the connection shares with another that has no group (or that name as its group), else Local or Remote |
| `environment` | `local`, `dev`, `staging`, `production`, `none` | `none` |
| `read_only` | `true`, `false` | As the environment has it: read-only on production. A Files connection: read-only |
| `password` | `none`, `keyring`, `ask`, `command`, `1password` | `none` |
| `password_command` | With `password = "command"`, and only then: the program that prints the password and its arguments, a list of strings. A file that holds one says `version = 11` | None |
| `password_account`, `password_reference` | With `password = "1password"`, and only then, both: the 1Password account's UUID and the password's secret reference (`op://vault/item/field`). PostgreSQL, MySQL, Redis and ClickHouse only. A file that holds them says `version = 18` | None |
| `ssh_secret` | `none`, `keyring`, `ask` | `none` |
| `driver` | `postgres`, `mysql`, `sqlite`, `bigquery`, `files`, `redis`, `clickhouse` | Required |
| `host`, `user`, `database` | Text | Empty |
| `port` | A number up to 65535 | 5432 for PostgreSQL, 3306 for MySQL, 6379 for Redis. [ClickHouse](#clickhouse-connections): 8123, or 8443 where `tls` is `require`, `verify-ca` or `verify-full` |
| `tls` | `disable`, `prefer`, `require`, `verify-ca`, `verify-full` | `prefer`. ClickHouse: `disable`, or `verify-full` where `port` is 8443 |
| `ca_file` | The path of a certificate file, PEM or DER | None |
| `sqlite_path` | The path of a SQLite file | None |

How a Files connection reads its CSV files is its `[connections.csv]`
table, written only when it is not the defaults, and a change for one
file is an `[[connections.override]]` table each:

```toml
[connections.csv]
header    = "detect"
delimiter = ";"
types     = "sample"

[[connections.override]]
file    = "returns.csv"
column  = "returned_at"
read_as = "text"
```

| Key | Values | Without it |
| --- | --- | --- |
| `header` | `detect`, `yes`, `no` | `detect` |
| `delimiter` | `detect`, `","`, `";"`, `"\t"`, `"\|"`: for `.csv` files, a `.tsv` is always read with a tab | `detect` |
| `types` | `sample` (from the first 20,000 rows), `all` (from every row), `text` (every column as text) | `sample` |

An override names its `file`, by its name with the extension, as the
folder has it, which is every file of that name, or by its path
(`~/Data/archive/orders.csv`), which is that file alone: in a list of
files from two folders, two files can share a name. It has one of `read_as = "text"` with the `column` it
reads as text, `null_values = ["N/A"]` (one value or more) with the
`column` whose values these are read as empty, or `skip = true`, which
leaves the file out. A column matches the file's in any case. An
override of a column the file does not have, or of a file the
connection does not open, does nothing. A file that holds either table
says `version = 8`.

The saved connections a Files connection attaches are an
`[[connections.attach]]` table each, in the order they were ticked:

```toml
[[connections.attach]]
connection = "6f1c2a9e-…"
as         = "bookshop_dev"
```

| Key | Values |
| --- | --- |
| `connection` | The `id` of a saved PostgreSQL, MySQL or SQLite connection: renaming it changes nothing here |
| `as` | The name SQL calls it by: lowercase letters, digits and `_`, once in the connection, and none of DuckDB's own (`main`, `memory`, `system`, `temp`, `information_schema`, `pg_catalog`) |

No password is kept here: each comes from the keyring when the Files
connection opens. A connection the file attaches that was deleted since
is said when the Files connection opens, and let go the next time it is
edited. A file that holds one says `version = 10`.

A PostgreSQL, MySQL or ClickHouse connection whose password is a token that expires
gets it from a command, run before each new connection to the database
(see [A password from a command](/connections/#a-password-from-a-command)):

```toml
[[connections]]
name             = "Bookshop production"
environment      = "production"
password         = "command"
password_command = ["gcloud", "sql", "generate-login-token"]
driver           = "postgres"
host             = "bookshop.db.example.com"
user             = "ada@example.com"
tls              = "verify-full"
ca_file          = "/home/ada/bookshop-server-ca.pem"
```

The token logs in as you, so check the server before it is sent:
`verify-full` with the server's CA, as here. On PostgreSQL, where the
server's certificate does not carry the host's name, `verify-ca` checks
the certificate against the CA but not the name; MySQL has no
`verify-ca` yet. `require` encrypts the connection but takes any
server's word for who it is.

For AWS RDS, `["aws", "rds", "generate-db-auth-token", "--hostname",
"…", "--port", "5432", "--username", "…"]`, with the connection's own
`host`, `port` and `user`; for Azure,
`["az", "account", "get-access-token", "--resource-type", "oss-rdbms",
"--query", "accessToken", "-o", "tsv"]`. The SSH secret is never a
command's.

A PostgreSQL, MySQL, Redis or ClickHouse connection can name where in 1Password its password
is (see [A password from 1Password](/connections/#a-password-from-1password)).
The file then has the place and never the password:

```toml
version = 18

[[connections]]
name               = "Bookshop production"
environment        = "production"
password           = "1password"
password_account   = "BOOKSHOPBOOKSHOPBOOKSHOP22"
password_reference = "op://Bookshop/Orders database/password"
driver             = "postgres"
host               = "bookshop.db.example.com"
user               = "ada"
database           = "bookshop"
tls                = "verify-full"
```

Both are required, and neither goes with another `password`. The account is
its UUID, 26 letters and digits, not its sign-in address. `ssh_secret`
cannot be `1password`. Such a connection is not open to agents, whatever
its `[connections.agents]` table says, nor is a Files connection that
attaches it.

A Redis connection keeps its `user` (empty for the default user) beside
its host and port, and the rest in tables of its own: no `tls`,
`ca_file` or `database` at its top, and no `[connections.agents]` table:
what programs may read of its keys is
[a table of its own](#keys-for-programs). It is saved read-only. A file
that holds one says `version = 12`, or a later version where something
else in it asks for one, as that table does (`version = 15`). A Redis
connection with `password = "1password"` uses `version = 18` and gives
programs no access to its keys.

```toml
[[connections]]
id          = "3f0c8f2f-7a11-4b7b-9c56-6a0c1f0e5a52"
name        = "Bookshop cache"
environment = "dev"
read_only   = true
password    = "keyring"
driver      = "redis"
host        = "localhost"
port        = 6379
user        = ""

[connections.redis]
database = 0

[connections.redis.tls]
enabled     = false
verify_host = true

[connections.redis.browsing]
separator = ":"
page      = 1000
match     = "*"
key_limit = 100000
```

| Key | Values | Without it |
| --- | --- | --- |
| `redis.database` | A number | 0 |
| `redis.tls.enabled` | `true`, `false` | `false` |
| `redis.tls.ca`, `redis.tls.cert`, `redis.tls.key` | The path of a file; `cert` and `key` go together | None |
| `redis.tls.verify_host` | `true`, `false` | `true` |
| `redis.browsing.separator` | Text; empty lists the keys flat | `":"` |
| `redis.browsing.page` | `500`, `1000`, `5000` | `1000` |
| `redis.browsing.match` | A `SCAN MATCH` pattern | `"*"` |
| `redis.browsing.key_limit` | A number from 1 | `100000` |

### Keys for programs

`[connections.redis.programs]` asks for the keys programs may read:

```toml
[connections.redis.programs]
access       = "values"
prefixes     = ["cart:", "session:", { base64 = "/wA=" }]
keys         = 100
elements     = 50
bytes        = 16384
steps        = 100
timeout_secs = 10
```

| Key | Values | Without it |
| --- | --- | --- |
| `access` | `off`, `names`, `values` | `off` |
| `prefixes` | At most 32 beginnings of key names, 1 to 256 bytes each: text, or `{ base64 = "…" }` for one that is not UTF-8. None empty, and none that begins another | None: nothing is read |
| `keys` | The most keys of a page, 1 to 1000 | 100 |
| `elements` | The most elements of a value's preview, 1 to 500 | 50 |
| `bytes` | The most bytes of a preview, 1 to 131072 | 16384 |
| `steps` | The most `SCAN` steps of one call, 1 to 1000. The editor has no field for it | 100 |
| `timeout_secs` | How long one call may take, 1 to 60 | 10 |

The file only asks. Programs read none of it until you confirm **Let
programs read these keys** in Tabletist, which the file cannot do. What
you make less here is less at once. See
[Let programs read keys](/connections/#let-programs-read-keys).

A file with this table needs at least `version = 15`.
An older Tabletist refuses
the whole file rather than read the connection without its limits: update
every computer that shares the file first.

### ClickHouse connections

A ClickHouse connection has the keys of a PostgreSQL or MySQL one. It is
always read-only, whatever `read_only` says, and a
`[connections.agents]` table on it is refused: programs get nothing of
it.

```toml
version = 16

[[connections]]
id          = "8d5b1c36-2f0e-4c7a-9a41-7be2d0c4f913"
name        = "Bookshop events"
environment = "production"
read_only   = true
password    = "keyring"
driver      = "clickhouse"
host        = "ch.example.com"
port        = 8443
user        = "tabletist"
database    = "bookshop"
tls         = "verify-full"
```

A file that holds one needs at least `version = 16`. An older Tabletist refuses the
whole file and starts with no connections: see
[Going back to an older version](#going-back-to-an-older-version).

A tunnel is the connection's `[connections.ssh]` table: `host`, and
optionally `port` and `user`, `auth` (`password`, `key-file` or `agent`),
and with `key-file` the `key` to use.

What agents may do on a connection is its `[connections.agents]` table:
`access` (`off`, `published` or `read`: see
[access levels](/agents/#access-levels)), `rows`, the most rows of an answer (1 to 5000),
and `timeout_secs`, how long a statement may run (1 to 60). Without the
table, or a key of it, a connection is `off`, with 500 rows and 10 seconds.

The table can also say which tables agents may not read, with one of two
lists:

```toml
[connections.agents]
access = "read"
hidden = ["customers", "sales.orders"]
```

`hidden` names the tables agents may not read, and every other one they
may. `only` names the tables they may read, and no others, the ones made
later included: `only = []` hides every table. A name without a schema is
that table in every schema, and a name with a dot or a double quote in it
is written in double quotes, with the quote doubled: `sales."q1.orders"`.
A view over a hidden table is hidden with it, and so are a partition and a
child table of one. While anything is hidden, agents may not read the
system catalogs either (`information_schema`, `pg_catalog`, `mysql`,
`sqlite_schema` and the rest). If a table that `hidden` names is renamed
or dropped, agents may not use the connection at all until you take the
name out of the list or put the right one in.

`masked` names the columns whose values agents get as `•••`, every value,
an empty one too:

```toml
[connections.agents]
access = "read"
masked = ["orders.email", "sales.customers.phone"]
```

An entry is a table and a column, or a schema, a table and a column, each
part written as in `hidden`. One without a schema is that column of the
table of that name in every schema. Agents may select a masked column as
it is, and may not filter, join, sort, group or compute on it, nor on any
column of the same name in any table. A view that reads one is refused,
and so is any view over its table on MySQL. Its partitions and child
tables have it masked too, and so does a generated column of its table.
If a column that `masked` names is renamed or dropped, agents may not use
the connection at all until you take it out of the list or put the right
one in.

The table also asks for what programs may
[propose](/proposed-changes/) on the connection:

```toml
[connections.agents]
access              = "read"
rows                = 500
timeout_secs        = 10
propose             = [{ table = "main.orders", operations = ["update", "delete"] }, { table = "main.notes", operations = ["insert"] }]
propose_rows        = 20
propose_bytes       = 262144
propose_pending     = 10
propose_expiry_secs = 900
```

| Key | Values | Without it |
| --- | --- | --- |
| `propose` | The tables programs may propose changes to, each a `schema.table` name with its `operations`: `insert`, `update`, `delete`. At most 100 tables | Programs propose nothing |
| `propose_rows` | The most rows one proposal changes, 1 to 100 | 100 |
| `propose_bytes` | The most bytes of one proposal's values and of the rows it reads, 1 to 1048576 | 262144 |
| `propose_pending` | The most proposals waiting at once on the connection, 1 to 10 | 10 |
| `propose_expiry_secs` | How long one waits for you, 60 to 3600 | 900 |

The file only asks. Programs propose nothing until you confirm **Let
programs propose changes to these tables** in Tabletist, which the file
cannot do: a `propose` written here, by you or by a program, is held
until then, and **Keep** does not keep it. A connection that is
read-only, at **Production** or with no environment, or not at `read`,
takes no proposal whatever the file says.

A file with a password kept in 1Password says `version = 18`, and an older
Tabletist refuses it. Otherwise, a file with a [ClickHouse connection](#clickhouse-connections) says
`version = 16`. Otherwise, one with a
[`[connections.redis.programs]`](#keys-for-programs) table says
`version = 15`. Otherwise, one in which a connection has `propose`
says `version = 14`: an older
Tabletist refuses it rather than drop what it asks. Otherwise, a file in
which a connection's `access` is `published` says `version =
13`: an older Tabletist refuses it rather than read that level as another.
Otherwise, a file with a Redis connection says `version = 12`, and
otherwise a file in
which a connection masks a column says `version = 6`, one in
which a connection hides a table and masks none says `version = 5`, one
in which a connection has the table and neither hides nor masks says
`version = 4`, and one in which none has it stays `version = 3`. Agents
use the table only while
`[mcp] enabled` is `true` in `settings.toml`. **Stop agents here**, in a
connection's Agents tab, stops the agents working on it and sets its
`access` to `off`, so that an agent that connects again does not see it.

## Agent access changed outside Tabletist

A change to either file that lets agents do more than Tabletist last
showed you is not applied at once: turning `[mcp] enabled` on, a
connection's `access` up from `off`, a connection hiding less (a name
taken out of `hidden` or put into `only`, or a `hidden` list made an
`only` one), or a connection masking less: a name taken out of `masked`,
or one that named a column in every schema made to name it in one.
Tabletist says what
changed in a bar under the top of the window, and until you answer,
agents may do what they could before. **Keep** applies the change. **Put
back** undoes it in the files: it turns `[mcp] enabled` off, sets the
connection's `access` back to `off`, or puts its tables or its masked
columns back as they were, and leaves your other settings and connections
as they are. While a name taken out of `masked` is held, a column put into
it at the same time is masked at once. A change that
lets agents do less applies at once.

A `propose` added or widened here (a table, an operation, a larger
limit) is never kept by that bar: only its own confirmation keeps it. A
`propose` narrowed or taken out applies at once, and revokes what waits
on the tables it no longer names.

Turning agents on in Tabletist itself, with **Turn on** in a connection's
Agents tab or the switch in **Settings › Agents & CLI**, is never held. What you
approved is kept in the [approval record](/agents/#the-approval-record),
checked against the system keyring: a raise written in this file, a
target changed (its host, database, file, user, SSH host or password's
source), or larger limits, are held until you keep them in **Review
programmatic access**. Tabletist still writes `agents_shown.json` from
the record, for an older version to read; this version decides nothing
by it.

Edit the file while Tabletist is closed. Tabletist writes the whole file
again when you change a connection, so a comment you add is not kept.

Tabletist reads the file strictly. A key it does not know, or a value a key
cannot have, is an error and not something it skips: a line such as
`read_onyl = true` must not pass for a connection that may write. When the
file cannot be read, Tabletist starts with no connections, says which line
is wrong, and keeps the file beside itself as `connections.toml.bad` (or
`.bad.1` when that name is taken: the notice says which). Fix the line and
rename the file back. When each connection last connected is kept. What
Tabletist says of the line never repeats a value written on it.

Until you rename the file back or remove it, every start says that it is
there, and loads no connection.

### Going back to an older version

Tabletist writes the file as the oldest version that holds what is in it.
A Tabletist that does not know that version refuses the whole file, sets
it aside as above, and starts with no connections. Before you go back to
one, take out what it does not know, with the newer Tabletist still
installed:

| The file says | Because of | Before going back |
| --- | --- | --- |
| `version = 18` | A password in 1Password | Choose another password source |
| `version = 16` | A ClickHouse connection | Delete each ClickHouse connection |
| `version = 15` | Keys programs may read on a Redis connection | Quit Tabletist, delete each `[connections.redis.programs]` table from the file, start it again and save any connection. **Programs** set to **Off** keeps the table |

The next save writes the lower version when nothing in the file needs the
higher one. Before you start the older version, check the `version` key,
which stands below the comment at the top of the file, and keep a copy of
the file.

Versions before this one kept the connections in `connections.json`.
Tabletist reads that file once, at the first start that finds no
`connections.toml`, writes `connections.toml` and `last_used.json` from
it, tells you, and leaves it where it is. If the old file itself cannot
be read, it is kept aside in the same way and nothing is written for
it, so it is read again once it is mended.

At the next start, which finds `connections.toml`, Tabletist notes in its
state folder that the connections have moved (`connections.moved`). From
then on `connections.json` is not read again, whatever becomes of the new
file: the connections of the day they moved do not come back in place of a
`connections.toml` that was kept aside or removed. To have the old file
read once more, remove `connections.moved` as well.
