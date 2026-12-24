---
title: Standalone command line
description: Run Tabletist's read-only commands on a Linux server or CI runner without the app, from a profile an administrator provisions as root, with an audit log of every call.
---

`tabletist-cli` is Tabletist's [command line](/tabletist/command-line/)
without the app: no window, display, session bus, keyring or background
service. An administrator provisions a profile as root. A CI job, a
script or a coding agent running as an ordinary Linux user then reads
what the profile serves, with the same commands and answers as
`tabletist`, and every call goes into an audit log.

- **Linux only**, x86_64 and aarch64 with glibc. On macOS and Windows
  `tabletist-cli` starts, says its version and help, and refuses every
  command with `not_supported`.
- **PostgreSQL, MySQL, MariaDB and SQLite snapshots.** Files (DuckDB),
  BigQuery, Redis and SSH tunnels are refused.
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

Download `tabletist-cli-<tag>-<target>.tar.gz` and `checksums.txt` from
the [releases](https://github.com/igor-alexandrov/tabletist/releases),
check the archive, and install the program as root's:

```sh
sha256sum --check --ignore-missing checksums.txt
tar xzf tabletist-cli-<tag>-x86_64-unknown-linux-gnu.tar.gz
sudo install -m 0755 -o root -g root \
  tabletist-cli-<tag>-x86_64-unknown-linux-gnu/tabletist-cli /usr/local/bin/
tabletist-cli --version
```

It needs only the C and C++ runtime libraries every Linux has, and no
GUI library. It has no updater: to update, install the next release's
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

# A SQLite snapshot with a rollback journal (not WAL), root's.
sudo install -d -m 0755 -o root -g root /srv/tabletist /srv/tabletist/snapshots
sqlite3 shop.sqlite3 'PRAGMA journal_mode = DELETE;'
sudo install -m 0644 -o root -g root shop.sqlite3 /srv/tabletist/snapshots/shop.sqlite3.new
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
group or others. A password file must also give others no access at all:
`0640` with the workload's group, or `0600`. Anything else is refused,
never repaired.

### The password file

The whole file is the password, with one trailing line break taken off.
It is read only when a command opens that connection, never by `doctor`,
and never written to a log, an error or a command line. Write it from
standard input as above, never with the password as an argument
(`echo secret > file` puts it in your shell's history). Use a password
made for this role alone, and change it by writing a new file and
renaming it into place.

### The database role

Give the profile a role that can do no more than the profile allows:

```sql
CREATE ROLE tabletist_ci LOGIN PASSWORD '…';
GRANT SELECT ON orders_report, books TO tabletist_ci;
ALTER ROLE tabletist_ci SET statement_timeout = '10s';
ALTER ROLE tabletist_ci SET default_transaction_read_only = on;
```

On MySQL and MariaDB, `GRANT SELECT ON bookshop.orders_report TO …`.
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
hidden = ["customers", "billing.invoices"]
masked = ["orders.email"]

[[connections.bookshop.queries]]
name = "monthly_revenue"
revision = 3
title = "Orders and revenue in a month"
description = "Orders placed in the calendar month that starts on `month`, and their total."
sql = """
SELECT count(*) AS orders, sum(total) AS revenue
FROM orders
WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'
"""
parameters = [
  { name = "month", type = "date", description = "First day of the month" },
]
slots = [0]
columns = [
  { name = "orders", kind = "numeric" },
  { name = "revenue", kind = "numeric" },
]

# Descriptions for programs: provisioned here, never imported from a
# desktop. Each carries the shape it was written for.
[[connections.bookshop.tables]]
schema = "public"
table = "orders"
text = "One row per checkout."
shape = [
  { name = "id", kind = "integer" }, { name = "placed_at", kind = "timestamp with time zone" },
  { name = "total", kind = "numeric" }, { name = "email", kind = "text" },
]
columns = [{ name = "total", kind = "numeric", text = "Gross, with VAT, in EUR" }]

[[connections.bookshop.guidance]]
title = "Revenue"
text = "Revenue is the sum of orders.total by placed_at."
about = [
  { schema = "public", table = "orders", column = "total", shape = [{ name = "total", kind = "numeric" }] },
]

[connections.shop]
engine = "sqlite"
access = "published"
path = "/srv/tabletist/snapshots/shop.sqlite3"   # root:root 0644, chain root's

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = "SELECT title, year FROM books WHERE author = ? ORDER BY year"
parameters = [{ name = "author", type = "text" }]
slots = [0]
columns = [{ name = "title", kind = "text" }, { name = "year", kind = "numeric" }]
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
  [Saved queries](/tabletist/saved-queries/): a name, a title, the SQL,
  typed parameters, the slots that place them, and the columns the answer
  must have. Raise `revision` with each change, for people: the query's
  token changes by itself with anything it binds.
- **Limits** only lower: rows and the timeout are the least of the
  profile's, the [administrator's policy](/tabletist/administrator-policy/),
  Tabletist's own ceiling (5,000 rows, 60 seconds) and the command's
  `--limit` and `--timeout`.
- **Hidden tables and masked columns** work as the app's
  [hidden tables](/tabletist/agents/#hide-tables) and
  [masked columns](/tabletist/agents/#mask-columns) do.
- **Descriptions and guidance** are written in the profile, each with the
  shape it describes, and only for a `read` connection. A stale one is not
  sent. Nothing is imported from the app's `descriptions.json`.

## Run it

The workload names the profile on every command. There is no default
profile, and no variable or file that names one.

```sh
tabletist-cli --profile ci doctor
tabletist-cli --profile ci connections
tabletist-cli --profile ci tables bookshop --schema public
tabletist-cli --profile ci describe bookshop public.orders
tabletist-cli --profile ci search bookshop revenue
tabletist-cli --profile ci query bookshop 'SELECT count(*) FROM orders' --format json
tabletist-cli --profile ci queries shop
tabletist-cli --profile ci run shop books_by_author --param author='Ada Byron' --format csv
tabletist-cli --profile ci run bookshop monthly_revenue --param month=2026-12-01 --format json
tabletist --standalone --profile ci connections
```

The commands, their options, their formats and their exit codes are the
[command line's](/tabletist/command-line/), with three differences:
connections are the profile's keys, `propose`, `proposal` and `mcp` are
refused with `not_in_standalone`, and each error and note starts with the
program's own name (`tabletist-cli:`). A refusal is final: a program
should stop and say so, not try another way in.

`doctor` checks the profile folder, the profile, the administrator's
policy, each connection's files and the audit folder, without opening a
database or reading a password. It ends 0 when ready, 3 when the profile,
the policy or the audit log cannot be used, and 4 when the profile serves
nothing to this user.

### In CI

Run the job as the workload's user, never as root (root is refused), and
check the profile first:

```sh
tabletist-cli --profile ci doctor --format json
tabletist-cli --profile ci run bookshop monthly_revenue --param month=2026-12-01 --format json > revenue.json
```

In a container, provision the profile in the image as root, and run the
job as another user, with the audit folder on a volume that outlives the
container if you keep its log. A [coding agent](/tabletist/agents/) on
the runner uses the same commands: the
[skill](https://github.com/igor-alexandrov/tabletist/tree/main/skills/tabletist)
tells it to use `tabletist-cli --profile <name>` where an administrator
provisioned one.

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
  the call is answered, and the program says once that the log failed.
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
  [`/etc/tabletist/managed.toml`](/tabletist/administrator-policy/).

A command already running keeps what it read, and ends within its
timeout (at most 60 seconds). To stop one at once, act at the database:
`REVOKE` the role's grants, `ALTER ROLE tabletist_ci NOLOGIN`, end the
role's sessions, and change its password. Then take the workload's user
out of the profile's group.

## The administrator's policy

[`/etc/tabletist/managed.toml`](/tabletist/administrator-policy/) governs
standalone mode as it governs the app, with its rules matched against the
profile's connections, and read more strictly: a policy file that is not
root's, has a link on its way, cannot be read or does not parse forbids
every connection, with `administrator_forbids`. A policy that is not
there is no policy.

## When it is refused

With `--format json`, an error is one JSON object on stderr, with a
`code`:

| Code | Exit | What it means |
| --- | --- | --- |
| `invalid_arguments` | 2 | No `--profile`, a name that is not a profile's, or options that do not go together |
| `not_in_standalone` | 2 | `propose`, `proposal` or `mcp`: they need the app and a person |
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
| `connection_unavailable` | 9 | The database cannot be reached, its CA or password file is not as it must be, or a SQLite snapshot is in WAL mode or has a journal beside it |

`tabletist-cli --profile ci doctor` names the check that failed and what
to do about it.

## From the app to a server

A workflow that uses the app's command line on your computer moves to a
server or runner like this:

1. Write a profile for it. Name its connections as programs should name
   them, and copy each [published query](/tabletist/saved-queries/) the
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
