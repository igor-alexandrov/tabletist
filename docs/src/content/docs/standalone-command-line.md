---
title: Standalone command line
description: Run Tabletist's read-only commands on a Linux server or CI runner without the app, from a profile an administrator provisions as root, with an audit log of its calls.
---

`tabletist-cli` is Tabletist's [command line](/command-line/)
without the app: no window, display, session bus, keyring or background
service. An administrator provisions a profile as root. A CI job, a
script or a coding agent running as an ordinary Linux user then reads
what the profile serves, with the same commands and answers as
`tabletist`, and every call goes into an audit log, unless the profile
makes that log optional (see [The audit log](#the-audit-log)).

- **Linux only**, x86_64 and aarch64 with glibc 2.39 or newer (see
  [Install](#install)). On macOS and Windows
  `tabletist-cli` starts, says its version and help, and refuses every
  command with `not_supported`.
- **PostgreSQL, MySQL, MariaDB and SQLite snapshots.** Files (DuckDB),
  BigQuery, Redis and SSH tunnels are refused, and so are `keys`,
  `inspect` and `ttl`, which read [Redis keys](/command-line/#redis-keys)
  through the app.
- **Reads only.** `connections`, `capabilities`, `schemas`, `tables`,
  `describe`, `search`, `query`, `queries`, `run` and `doctor`.
  Proposals and MCP need a person in the app, and are refused with
  `not_in_standalone`.
- **Chosen, never fallen into.** Standalone mode is `tabletist-cli`, or
  `tabletist --standalone`, with a `--profile`. Plain `tabletist` always
  asks the running app, and when the app is not running it says so and
  stops. Neither ever falls back to the other.

## What it protects, and what it does not

A profile is root's. The workload that runs `tabletist-cli` cannot widen
a grant, add a query, change a query's SQL, point a profile at another
database, file or credential, raise a limit, lower a guard, weaken the
administrator's policy, or move the profile or the audit log. Nothing it
can write is read as configuration: not its working folder, `$HOME`, a
project file, an environment variable or a flag. A profile that does not
parse, is newer than this version, has an unsafe permission or names a
missing secret is refused, and says why.

:::caution
Standalone mode does not keep a database password from the user that
runs it. That user reads the password file to connect, so a program
running as that user can read the file too and connect without
Tabletist. Give each profile a database role that may only read what it
should, run each workload as its own Linux user, and isolate a workload
you do not trust with that role (a container, systemd sandboxing).
:::

It does not protect against root, or anything that can write the
profile's files. The SQL of a published query is not secret from the
workload: it is in the profile, which the workload reads. The audit log
belongs to the workload's user, which can edit it (see
[The audit log](#the-audit-log)). A command already running keeps the
profile it read until it ends (see [Revocation](#revocation)).

## Install

Download the archive for your release and architecture, and
`checksums.txt`, from the
[releases](https://github.com/igor-alexandrov/tabletist/releases), check
the archive, and install the program as root's:

```sh
TAG=vX.Y.Z                           # the release's tag, from its page
TARGET=x86_64-unknown-linux-gnu      # or aarch64-unknown-linux-gnu
sha256sum --check --ignore-missing checksums.txt
tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz"
sudo install -m 0755 -o root -g root \
  "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/
tabletist-cli --version
```

It is built on Ubuntu 24.04 and needs glibc 2.39 or newer (Ubuntu 24.04,
Debian 13, Fedora 40 or later: `ldd --version` says yours), with the C
library, libm, libgcc_s and libstdc++, and no GUI library. On an older
glibc, or on musl (Alpine), it does not start: build it from source
there, as below. It has no updater: to update, install the next release's
archive the same way. Profiles, secrets and audit logs stay where they
are.

From source, `cargo install --locked --path crates/tabletist-cli` builds
and installs `tabletist-cli` alone, without the app's build
dependencies.

### Beside the app

`tabletist-cli` and the app's `tabletist` are separate programs with no
state in common, so both can be installed on one computer.
`tabletist --standalone --profile ci <command>` runs the same code as
`tabletist-cli --profile ci <command>`, reads the same profile and writes
the same audit log. The app's own settings, connections, saved queries,
descriptions, keyring and log of agents' calls are never read in
standalone mode.

## Provision a profile

Everything below runs as root, once per workload. The example serves a
CI job, running as the user `ci`, a PostgreSQL database and a SQLite
snapshot.

```sh
# The workload's user and group, and its uid for the profile.
sudo groupadd --system tabletist-ci
sudo useradd --system --gid tabletist-ci --create-home ci
CI_UID=$(id -u ci)

# The profiles' folder, root's alone. No flag or variable moves it.
sudo install -d -m 0755 -o root -g root /etc/tabletist /etc/tabletist/standalone \
  /etc/tabletist/standalone/profiles /etc/tabletist/standalone/ca
sudo install -d -m 0750 -o root -g tabletist-ci /etc/tabletist/standalone/secrets

# The password, from stdin (never on a command line), readable by the group only.
sudo install -m 0640 -o root -g tabletist-ci /dev/null \
  /etc/tabletist/standalone/secrets/bookshop.password
printf '%s' "$BOOKSHOP_PASSWORD" \
  | sudo tee /etc/tabletist/standalone/secrets/bookshop.password >/dev/null

# The server's CA, and the profile, written beside its place and renamed into it.
sudo install -m 0644 -o root -g root bookshop-ca.pem /etc/tabletist/standalone/ca/
sed "s/^allowed_uids = .*/allowed_uids = [$CI_UID]/" ci.toml > ci.toml.ready
sudo install -m 0644 -o root -g root ci.toml.ready /etc/tabletist/standalone/profiles/ci.toml.new
sudo mv /etc/tabletist/standalone/profiles/ci.toml.new /etc/tabletist/standalone/profiles/ci.toml

# A SQLite snapshot with a rollback journal (not WAL), root's, readable by
# the workload's group alone.
sudo install -d -m 0755 -o root -g root /srv/tabletist /srv/tabletist/snapshots
sqlite3 shop.sqlite3 'PRAGMA journal_mode = DELETE;'
sudo install -m 0640 -o root -g tabletist-ci shop.sqlite3 /srv/tabletist/snapshots/shop.sqlite3.new
sudo mv /srv/tabletist/snapshots/shop.sqlite3.new /srv/tabletist/snapshots/shop.sqlite3

# The audit folder: root's parents, and a folder of the workload's own.
sudo install -d -m 0755 -o root -g root /var/lib/tabletist /var/lib/tabletist/standalone \
  /var/lib/tabletist/standalone/audit /var/lib/tabletist/standalone/audit/ci
sudo install -d -m 0700 -o ci -g tabletist-ci /var/lib/tabletist/standalone/audit/ci/"$CI_UID"

# Check, as the workload.
sudo -u ci tabletist-cli --profile ci doctor
```

Every folder from `/` to a profile, a CA file, a password file or a
SQLite snapshot must be root's, with no symbolic link on the way, and
writable by nobody else. The files must be root's and not writable by
group or others. Anything else is refused, never repaired.

The workload must also be able to read each file, since it runs as
itself and not as root. A password file and a snapshot are `root`, the
workload's group, `0640`: root writes them, the group reads them, and
others have no access. A password file others may read is refused. One
that is `root:root 0600` is root's alone, so the workload cannot open it:
`doctor` says the file cannot be read, and so does every call that opens
the connection. The profile and the CA file hold no secret, and are
`0644`. Keep a snapshot of data the workload should not see out of its
group, as you would the database it was made from.

### The password file

The whole file is the password, with one trailing line break taken off,
and an empty file is refused. It is read only when a command opens that
connection, and never written to a log, an error or a command line.
`doctor` opens it as the workload, to see that it can, and closes it
without reading a byte. Write it from
standard input as above, never with the password as an argument
(`echo secret > file` puts it in your shell's history). Use a password
made for this role alone, and change it by writing a new file and
renaming it into place.

### The database role

Give the profile a role that can do no more than the profile allows:

```sql
CREATE ROLE tabletist_ci LOGIN PASSWORD '…';
GRANT SELECT ON orders, books, authors TO tabletist_ci;
ALTER ROLE tabletist_ci SET statement_timeout = '10s';
ALTER ROLE tabletist_ci SET default_transaction_read_only = on;
```

On MySQL and MariaDB, `GRANT SELECT ON bookshop.orders TO …`, one table
at a time. Grant only the tables and views the profile's connection
should read: here not `customers`. A table the role cannot read needs no
`hidden`, and may not be named there: a hidden table the role cannot see
makes the connection unavailable, as in the app.
No superuser, no ownership of what it reads, and a read-only replica
where you have one. Tabletist runs every command in a read-only
transaction with a timeout too, but the role is the limit that holds
whatever reads the password file.

## The profile

A profile is one TOML file, `/etc/tabletist/standalone/profiles/<name>.toml`,
with the SQL of its queries inline, so one file is one approval. Nothing
in it is a secret: it may be readable by everyone.

```toml
# /etc/tabletist/standalone/profiles/ci.toml   root:root 0644
version = 1
description = "CI reads of the Bookshop"
# Required: the effective user ids that may use the profile
# (`id -u ci` on the host). Any other uid is refused.
allowed_uids = [997]

[audit]
# Days the audit log keeps a call; the administrator's log_days_min raises
# it. 1 to 3650, default 30.
days = 30
# Default true: a call is answered only once it is in the audit log.
required = true

[connections.bookshop]
engine = "postgres"            # sqlite | postgres | mysql
access = "read"                # off | published | read
host = "db.internal.example"
port = 5432
database = "bookshop"
user = "tabletist_ci"
password_file = "secrets/bookshop.password"   # root:tabletist-ci 0640
tls = "verify-full"            # verify-full | disable (literal loopback only)
ca_file = "ca/bookshop-ca.pem"                # root:root 0644
rows = 500                     # at most 5000
timeout_secs = 10              # at most 60
masked = ["orders.email"]       # said as •••

[[connections.bookshop.queries]]
name = "monthly_revenue"
revision = 3
title = "Orders and revenue in a month"
description = "Orders placed in the calendar month that starts on `month`, and their total."
sql = """
SELECT count(*) AS order_count, sum(total) AS revenue
FROM orders
WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'
"""
parameters = [
  { name = "month", type = "date", description = "First day of the month" },
]
slots = [0]
columns = [
  { name = "order_count", kind = "int8" }, # count(*) is a bigint
  { name = "revenue", kind = "numeric" },
]

# Descriptions for programs: provisioned here, never imported from a
# desktop. Each carries the shape it was written for, as the catalog gives
# it, and none is sent for a table with a masked column (orders, here).
[[connections.bookshop.tables]]
schema = "public"
table = "books"
text = "One row per title in the catalogue."
shape = [
  { name = "id", kind = "integer" }, { name = "title", kind = "text" },
  { name = "author_id", kind = "integer" }, { name = "publisher_id", kind = "integer" },
  { name = "price", kind = "numeric(8,2)" }, { name = "published", kind = "date" },
  { name = "in_print", kind = "boolean" },
]
columns = [{ name = "price", kind = "numeric(8,2)", text = "List price, in EUR, with VAT" }]

[[connections.bookshop.guidance]]
title = "In print"
text = "A book is on sale while in_print is true."
about = [
  { schema = "public", table = "books", column = "in_print", shape = [{ name = "in_print", kind = "boolean" }] },
]

[connections.shop]
engine = "sqlite"
access = "published"
path = "/srv/tabletist/snapshots/shop.sqlite3"   # root:tabletist-ci 0640, chain root's

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = """
SELECT b.title, b.published
FROM books AS b JOIN authors AS a ON a.id = b.author_id
WHERE a.name = ?
ORDER BY b.published
"""
parameters = [{ name = "author", type = "text" }]
slots = [0]
columns = [{ name = "title", kind = "text" }, { name = "published", kind = "date" }]
```

Tabletist reads a profile strictly: a key it does not know, a key
written twice, a value out of its bounds or a `version` other than 1
makes the whole profile unusable, and the error names the key, never its
value. A query that would not pass the app's checks for a published
query does too: a profile is approved whole or not at all.

- **Connections** are named by their key (`bookshop`, `shop`): lowercase
  letters, digits, `-` and `_`. A connection's `access` is `read` (every
  read command), `published` (its queries alone, by `queries` and `run`)
  or `off` (not served, not listed, not named).
- **Servers** take `host`, `port`, `database`, `user`, `password_file`,
  `tls` and `ca_file`. `tls = "verify-full"`, the default, trusts the CA
  file alone and checks the server's name. `tls = "disable"` is accepted
  only for the host `127.0.0.1` or `::1`, such as a local proxy that
  verifies by itself. `engine = "mysql"` serves MySQL and MariaDB.
- **A SQLite connection** takes `path`, absolute, to a snapshot in a
  root's folder: rollback journal, not WAL, with no `-wal`, `-shm` or
  `-journal` file beside it. It is opened read-only and never changed.
  Publish a new snapshot by writing a new file in the folder and renaming
  it over the old one.
- **Queries** are published queries, as in
  [Saved queries](/saved-queries/): a name, a title, the SQL,
  typed parameters, the slots that place them, and the columns the answer
  must have: each column's name and the database's word for its type, as
  `query --format json` shows it (`int8` for a PostgreSQL `count(*)`,
  `numeric`, `text`, a SQLite column's declared `date`). An answer whose
  columns differ is refused with `operations_paused`. Raise `revision`
  with each change, for people: the query's token changes by itself with
  anything it binds.
- **Limits** only lower: rows and the timeout are the least of the
  profile's, the [administrator's policy](/administrator-policy/),
  Tabletist's own ceiling (5,000 rows, 60 seconds) and the command's
  `--limit` and `--timeout`.
- **Hidden tables and masked columns** work as the app's
  [hidden tables](/agents/#hide-tables) and
  [masked columns](/agents/#mask-columns) do.
- **Descriptions and guidance** are written in the profile, each with the
  shape it describes (the column names and types `describe` shows), and
  only for a `read` connection. A stale one is not sent, and neither is
  one about a hidden table or a table with a masked column. Nothing is imported from the app's `descriptions.json`.

## Run it

The workload names the profile on every command. There is no default
profile, and no variable or file that names one.

```sh
tabletist-cli --profile ci doctor
tabletist-cli --profile ci connections
tabletist-cli --profile ci tables bookshop --schema public
tabletist-cli --profile ci describe bookshop public.books
tabletist-cli --profile ci search bookshop revenue
tabletist-cli --profile ci query bookshop 'SELECT count(*) FROM orders' --format json
tabletist-cli --profile ci queries shop
tabletist-cli --profile ci run shop books_by_author --param author='Mei Arakawa' --format csv
tabletist-cli --profile ci run bookshop monthly_revenue --param month=2026-12-01 --format json
tabletist --standalone --profile ci connections
```

The commands, their options, their formats and their exit codes are the
[command line's](/command-line/), with four differences:
connections are the profile's keys, `propose`, `proposal` and `mcp` are
refused with `not_in_standalone`, so are `--investigation` and
`--reference`, and each error and note starts with the
program's own name (`tabletist-cli:`). A refusal is final: a program
should stop and say so, not try another way in.

[`--compact`](/command-line/#compact-json) works here as it does with the
app:

```sh
tabletist-cli --profile ci describe bookshop public.books --compact
```

`--investigation` and `--reference` point a person to a call in the
desktop app's log. A profile's calls are in its own
[audit log](#the-audit-log), which the app does not read or import, so a
call made here has no reference and cannot be replayed in the app.

`doctor` checks the profile folder, the profile, the administrator's
policy, each served connection's files and the audit folder, on this
computer alone: it opens no database, reads no password and asks no app.
It ends 0 when ready; 3 when the profile, the policy, a required audit
log, or a served connection's CA file, password file or snapshot cannot
be used; and 4 when the profile serves nothing to this user. Ready says
the files are in order, not that the database answers: the first call
does that. The audit log is looked at by its folder's and files' owners
and modes alone; `doctor` never opens it, so a log file that is damaged
inside is found by the first call, as `audit_unavailable`.

### In CI

Run the job as the workload's user, never as root (root is refused), and
check the profile first:

```sh
tabletist-cli --profile ci doctor --format json
tabletist-cli --profile ci run bookshop monthly_revenue --param month=2026-12-01 --format json > revenue.json
```

In a container, provision the profile in the image as root, and run the
job as another user, with the audit folder on a volume that outlives the
container if you keep its log. A [coding agent](/agents/) on
the runner uses the same commands: the
[skill](https://github.com/igor-alexandrov/tabletist/tree/main/skills/tabletist)
tells it to use `tabletist-cli` only where you chose standalone mode for
it and named the profile, and never to guess a profile or switch modes on
its own.

## The audit log

Each call is written to
`/var/lib/tabletist/standalone/audit/<profile>/<uid>/audit.sqlite3`, one
log for each profile and user: never the app's log of agents' calls. It
keeps what the app's log keeps: the command, the connection, the
statement and values of a `query`, the token and revision of a `run`, how
many rows, how it ended and when. Never a row, a password or a database's
error text.

- **Where**: the folders above `<uid>` are root's, and `<uid>` is the
  workload's, mode `0700`, made by the administrator. Tabletist never
  makes a folder there, and creates the log's files as `0600`. A log file
  that is a link, another user's, not `0600`, or with a second name (a
  hard link) is refused.
- **Required**: with `required = true`, the default, a call is refused
  with `audit_unavailable` when the log cannot be opened, and a call
  whose entry cannot be written gives no rows. With `required = false`
  the log is optional: the call is answered without it, the program says
  once on stderr that the call is not in the log, and `doctor` says the
  folder's problem and is still ready.
- **Retention**: each command deletes, from its own log, calls older than
  the profile's `audit.days` (default 30), or the administrator's
  `log_days_min` when that is longer. One profile's retention never
  touches another's log.
- **Who can change it**: the workload's user owns its log and can edit or
  delete it. It is a record for the administrator, not a tamper-proof
  one. Where that matters, also keep the database's own logs, or the
  job's output, somewhere the workload cannot write.

## Revocation

Every command reads the profile and the policy afresh, so each of these
takes effect at the next command:

- Remove a query from the profile: its token stops working.
- Set a connection's `access = "off"`, or remove it.
- Remove the user's uid from `allowed_uids`, or remove the profile.
- Remove the password file.
- Set `[agents] allowed = false` in
  [`/etc/tabletist/managed.toml`](/administrator-policy/).

A command already running keeps what it read. Its query ends within
its timeout (at most 60 seconds), counted from when the query starts: a
command still waiting for `--params-stdin` or `--sql-stdin` holds the
profile it read for as long as its input takes, so no bound covers the
whole command. To stop one at once, act at the database:
`REVOKE` the role's grants, `ALTER ROLE tabletist_ci NOLOGIN`, end the
role's sessions, and change its password. Then take the workload's user
out of the profile's group.

## The administrator's policy

[`/etc/tabletist/managed.toml`](/administrator-policy/) governs
standalone mode as it governs the app, with its rules matched against the
profile's connections, and read more strictly: a policy file that is not
root's, has a link on its way, cannot be read or does not parse forbids
every connection, with `administrator_forbids`. A policy that is not
there is no policy.

## When it is refused

With `--format json`, an error is one JSON object on stderr, with a
`code`. One kind of mistake is not: a command line that does not parse
(an unknown option, a missing argument, an option's value that is not one
of its choices) gets clap's text on stderr and exit 2, before any profile
is read, whatever `--format` says. A mistake in a `run`, whose values may
be secret, is said without them.

| Code | Exit | What it means |
| --- | --- | --- |
| `invalid_arguments` | 2 | No `--profile`, a name that is not a profile's, or options that do not go together |
| `not_in_standalone` | 2 | `propose`, `proposal`, `mcp`, `--investigation` or `--reference`: they need the app and a person |
| `not_supported` | 2 | Not Linux |
| `unknown_profile` | 3 | No profile of that name |
| `profile_untrusted` | 3 | The profile, or a folder on its way, is a link, not root's, or writable by another user |
| `profile_invalid` | 3 | The profile does not parse or breaks a bound; the error names the key |
| `profile_not_allowed` | 3 | This uid is not in `allowed_uids` (root never is) |
| `administrator_forbids` | 3 | The administrator's policy forbids it, or cannot be read |
| `audit_unavailable` | 3 | The audit log is required and cannot be opened or written |
| `unknown_connection` | 4 | No connection of that name served to this user |
| `operations_only` | 5 | The connection serves its published queries alone |
| `table_hidden` | 5 | The profile or the policy hides that table |
| `query_changed` | 5 | The published query changed since its token was read |
| `connection_unavailable` | 9 | The database cannot be reached, its CA or password file is not as it must be or cannot be read, or a SQLite snapshot cannot be read, is in WAL mode or has a journal beside it. The message names the connection and the kind of problem |

`tabletist-cli --profile ci doctor` names the check that failed and what
to do about it.

## From the app to a server

A workflow that uses the app's command line on your computer moves to a
server or runner like this:

1. Write a profile for it. Name its connections as programs should name
   them, and copy each [published query](/saved-queries/) the
   workflow runs into it, with its SQL, parameters, slots and columns.
   Copy the descriptions and guidance it needs. Nothing is read from the
   app's files.
2. Make a database role and a password file for the profile, instead of
   the app's saved login and keyring.
3. Change `tabletist` to `tabletist-cli --profile <name>` in the
   workflow, and each connection's name to its key in the profile.
4. Run `doctor` as the workload's user, then the workflow.

The app keeps working as before on the computers that have it: plain
`tabletist` never reads a profile.
