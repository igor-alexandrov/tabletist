---
title: Connections
description: Every field of a connection, importing connections from other apps, connection URLs, Redis, ClickHouse, TLS modes, SSH tunnels, host keys, passwords and read-only connections.
---

A connection is what Tabletist needs to reach one database, or a folder
or list of data files: where it is, how to sign in, and how careful to be
with it. This page goes through the picker, every field, connection
URLs, TLS, SSH tunnels, passwords and read-only connections. To save your
first one, start with [Getting started](/getting-started/#add-a-connection).

## The picker

:key[Mod+O]{omarchy="Ctrl+Shift+C"} opens the picker with your
saved connections. Each row shows
the connection's environment and when it was last used, and
**Find connection…** searches by name, by the group you gave it, or by
`user@host:port/database`.

<a class="shot" href="/assets/images/macos-connections.webp"><img src="/assets/images/macos-connections.webp" alt="The connection picker: three connections named Bookshop grouped under that name, and two local ones" width="2560" height="1600" loading="lazy"></a>

A connection you put in a group, with **Group** in its form, is listed
under that group: production and staging, one group per product, or
whatever suits you. Of the others, those with exactly the same name form
a group under that name, which suits one database in several
environments, and the rest are listed under **Local** or **Remote**.
Groups are listed by name, with Local and Remote last, and a group
written in another case is the same group.

To move a connection to another group, pick one under **Group** in its
row's menu (its **…** button, or a right-click): the groups the picker
shows, its own ticked, and **New group…**, which opens its form with the
Group field ready for a name. :look[In the Omarchy look, `m` lists the groups (`j` `k`, :key[Enter], :key[Esc]), and **new group…** there asks for the name in the status line.]{omarchy all}
Picking the group it would be in anyway takes its own away.

A group you named is renamed from its heading: right-click it and choose
**Rename group…**:look[, or, in the Omarchy look, press `R` on one of its rows and type the new name in the status line]{omarchy all}.
:key[Enter] renames every connection under the heading, and :key[Esc]
keeps the name. Renaming a group to the name of
another puts the two together. Local, Remote and a shared name are not
groups you named, and have nothing to rename.

The switch after **Find connection…**, **Groups** or **Environment**,
heads the list by environment instead: Production, Staging, Dev, Local,
then No environment, each connection in the order you saved it, and an
environment with none left out. :look[In the Omarchy look the switch is `groups` `env` at the right of the filter line, and `g` flips it.]{omarchy all}
The picker remembers the choice. Folding a heading keeps to its view, so a
group named Production and the Production environment fold apart, and
an environment's heading has nothing to rename: :look[a row's menu, `m` and `R` still act]{omarchy all}:look[a row's menu still acts]{mac win linux}
on its group.

A connection can be open more than once. :key[Enter] shows a connection
that is already open, and :key[Shift+Enter], or **Open another** in its row's menu,
opens one more window of it, on its saved database.

:key[Mod+Backspace]{omarchy="`dd`"}, **Delete** in a row's menu,
or **Delete** in the connection's form asks at the bottom of the picker
before it deletes the connection. Where the keyring holds a secret of
the connection, it names the one that goes with it: the password, the
key's passphrase, the SSH password or SSH secret, or the password and
the SSH one. Keeping a connection asked
about from its form opens the form again, edits and all. Deleting cannot
be undone: the
connection goes with its saved password and SSH secret, its labels, and
what was last open on it.

## Import connections

Connections you already keep in PostgreSQL's files or in another app can
be brought in rather than typed again. **Import…** in the picker's
header, **Import connections** on the empty picker, or
:key[Mod+Shift+I]{omarchy="`I`"} in the picker opens the dialog:look[, and so does **File › Import Connections…** in the menu bar on macOS and Windows]{mac win all}. It lists the files it found where they
usually are, and **Choose a file…** opens any other. Tabletist reads:

| File | Where it usually is |
| --- | --- |
| PostgreSQL's password file | `~/.pgpass`, or `PGPASSFILE`; `%APPDATA%\postgresql\pgpass.conf` on Windows |
| PostgreSQL's service file | `~/.pg_service.conf`, or `PGSERVICEFILE`; `%APPDATA%\postgresql\.pg_service.conf` on Windows |
| A pgAdmin servers export | wherever you saved it from pgAdmin's **Tools › Import/Export Servers…** |
| DBeaver's connections | `data-sources.json` in DBeaver's workspace, under `General/.dbeaver/` |

Nothing is saved until you review it. The review lists each connection
with a box to import it, and the details of the one you pick: its name
and user, which you can change, where it points, its TLS mode and SSH
tunnel, its environment and whether it is read-only, and what was left
out. A connection that is already saved is listed unticked. **Import**
saves the ticked ones.

:::caution
Every imported connection opens read-only until you turn that off, in the
review or later in its form. Choose each one's environment in the review:
Tabletist starts from DBeaver's connection type, else from where the
connection points, but only you know which one is production. While
production connections open read-only in Settings, a production one cannot
be made writable in the review: change that setting first.
:::

Passwords are never imported. A password, a password command or a
password file named in the file is left where it is, and the connection
asks for its password when it connects; save it in the keyring then, or
in the connection's form. Tabletist reads only the file you chose: it
opens no file that one names, runs no command, and writes nothing that
the file holds to its log. DBeaver's `credentials-config.json` is never
read.

Some entries are not imported, and the review says why under **Not
imported**:

- a line of `.pgpass` whose host is `*`: it matches any server, so it is
  no one connection. A port, database or user of `*` is imported with the
  default port, or with no database or user named;
- a connection through a Unix socket, through several hosts, or to a
  host name and a different `hostaddr`;
- a connection through a proxy, a Kubernetes or AWS tunnel, SSH jump
  hosts, or one of DBeaver's network profiles;
- a sign-in other than a password (Kerberos, a cloud's tokens);
- a TLS mode Tabletist does not know, and a check it cannot make
  (`channel_binding=require`, `sslcrl`, `require_auth`,
  `sslrootcert=system` with a mode weaker than `verify-full`): imported,
  it would connect less safely than the file asks;
- a connection that checks the server against a CA certificate Tabletist
  cannot take over: one kept inside the file, in a Java keystore, or at a
  path written with DBeaver's variables;
- an engine Tabletist does not open, and one that takes its settings from
  a `pg_service.conf` service (import that file instead);
- a PostgreSQL connection of DBeaver's whose driver properties name
  another host, port or database than its address does;
- one whose TLS settings and driver properties name different CA
  certificates, where its URL names none, or whose URL has an empty
  `sslrootcert`;
- one with its own `sslhostnameverifier`, or an `sslfactory` other than
  the PostgreSQL driver's `LibPQFactory` and `NonValidatingFactory`:
  Tabletist cannot tell what it checks;
- one whose URL the PostgreSQL driver would not open as written: with
  `user:password@` before the host, a second `/` in the path, or a `%`
  that encodes nothing.

When a file names a TLS mode in two places, the stricter one is kept.

A PostgreSQL connection of DBeaver's that turns TLS on without naming a
mode is imported as `verify-full`, also with `NonValidatingFactory`. With
that factory the PostgreSQL driver still checks the server's host name but
not its certificate; Tabletist checks a host name only together with the
certificate, so it checks both. A mode the entry names, such as
`sslmode=require`, is kept.

Tabletist reads a PostgreSQL URL of DBeaver's as the PostgreSQL driver
does:

- `host`, `port` and `dbname` in its query replace the ones in its
  address, and the last of a repeated parameter counts:
  `jdbc:postgresql://db/shop?port=6432` connects to port 6432;
- its `user` and `sslrootcert` are used before those in DBeaver's own
  fields and driver properties;
- in the database's name and in the parameters' values, `%20` and `+` are
  a space and `%2B` is a plus. A parameter's name is taken as written:
  `%68ost` is not `host`.

A PostgreSQL entry that names no CA certificate gets PostgreSQL's default
one (`~/.postgresql/root.crt`, or `%APPDATA%\postgresql\root.crt` on
Windows) where that exists and the entry's own app would use it: with
`require`, `verify-ca` or `verify-full` from the service file or pgAdmin,
and with `verify-ca` or `verify-full` from DBeaver. With neither, a
`verify-ca` entry is not imported: there is nothing to check the server
against. A `root.crl` beside the default certificate is a revocation list,
which Tabletist cannot check: a service file or pgAdmin entry that would
use it is not imported.

For MySQL and MariaDB, Tabletist checks a certificate only together with
the host name. A DBeaver connection that checks the certificate alone, or
names a CA certificate and only requires TLS, is imported as
`verify-full`, and the review says so.

## Another database of the server

The chip of the connection you are in (the start screen's **Switch
database** and quick open's open the same menu) lists the server's other
databases, where it has more than one. Picking one switches the window to
it: the tables close, and the SQL editors stay.
:look[Cmd-click or Cmd+Enter (Ctrl on Windows and Linux, Ctrl+Enter in the Omarchy look)]{all}:look[Cmd-click or :key[Mod+Enter]]{mac}:look[Ctrl-click or :key[Mod+Enter]]{win linux}:look[Ctrl-click or :key[Ctrl+Enter]]{omarchy}
opens it in a new window instead, right after this one and in front, with a session of
its own. The row under the pointer or the keyboard names the key. The new
window connects with the password this one connected with, so nothing is
asked again, and this one keeps its tables, editors and edits. Do it on
the database you are on for a second window on it. The chips tell the
windows apart by their database. The next time Tabletist starts, each
window opens again on its own database, with its own tables and SQL
editors where
**Restore tabs and filters** is on.

## Fields

| Field | Notes |
| --- | --- |
| **Name** | Left empty, it becomes `user@host:port/database`, the file's name or the BigQuery project |
| **Type** | SQLite, PostgreSQL, MySQL, BigQuery, Files, Redis or ClickHouse, as radio buttons in rows above the name. :look[In the Omarchy look each type is a Tab stop and Enter or Space picks it; in the other looks the type is one Tab stop and the arrow keys choose.]{all}:look[The type is one Tab stop and the arrow keys choose.]{mac win linux}:look[Each type is a Tab stop and :key[Enter] or :key[Space] picks it.]{omarchy} MySQL is also for [MariaDB](#mariadb). Changing it keeps the name, the environment and whatever was typed for the other types until the dialog closes. Saving a connection you have used under another type asks first |
| **Group** | The group the picker lists it under: one the picker shows, or **New group…**, which turns the box into a field for a new group's name (Esc goes back). A connection put in the group it would be in anyway, the name it shares, Local or Remote, has none of its own, and follows its name and server. See [The picker](#the-picker) |
| **Environment** | local, dev, staging, production or none. Sets the connection's color |
| **File** | SQLite only |
| **Project**, **Key file** | BigQuery only. See [BigQuery](#bigquery) |
| **Source** | Files only. See [Files](#files) |
| **Host**, **Port** | The port defaults to 5432 for PostgreSQL, 3306 for MySQL and 6379 for Redis, and for ClickHouse [follows the SSL mode](#clickhouse) |
| **Database**, **Username**, **Use TLS**, **Browsing** | Redis only. See [Redis](#redis) |
| **Database** | Left empty, PostgreSQL uses the user's name, MySQL selects no database and ClickHouse uses the user's default one |
| **User**, **Password** | See [Passwords](#passwords) |
| **SSL mode**, **CA certificate** | See [TLS](#tls) |
| **Connect through SSH tunnel** | See [SSH tunnels](#ssh-tunnels) |
| **Open read-only** | See [Open read-only](#open-read-only) |
| **Agents** | See [Agents](#agents) |

**Test** checks the connection without saving it.

<a class="shot" href="/assets/images/macos-connection-edit.webp"><img src="/assets/images/macos-connection-edit.webp" alt="The connection dialog with every field filled in for a production database behind an SSH tunnel" width="2880" height="1800" loading="lazy"></a>

### MariaDB

A MariaDB server is opened as MySQL, and a `mariadb://` URL means the
same as `mysql://`. The footer names the server: `MariaDB 11.4.5`. Where
MariaDB is not MySQL:

- A JSON column is text to MariaDB (`LONGTEXT` with a check), and shows
  as text.
- Integer types keep their display width: `int(11)`.
- MariaDB does not list what a view reads, so Tabletist reads its
  definition. While anything is hidden or masked, agents may not read a
  view whose definition you may not see (without SHOW VIEW) or that
  Tabletist cannot read for its tables (see [Agents](#agents)).

## Files

A Files connection opens data files as tables: CSV, TSV, Parquet, JSON
(an array), NDJSON (`.ndjson`, `.jsonl`), Excel (`.xlsx`, its first sheet)
and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
Try [querying a CSV](/csv-sql/), [joining one to PostgreSQL](/join-csv-postgres/)
or [opening a DuckDB database alongside Parquet](/duckdb-gui/).

- **Source** is a **Folder** or **Files**. Every supported file directly
  in a folder becomes a table; subfolders, hidden files and other files
  are left out, and a file added later shows the next time the connection
  opens. **Files** is a list you add files to (**Add files…**); × takes a
  file off the list and never off the disk.
- :look[In the Omarchy look the folder is typed, or picked with :key[Ctrl+O], and the list has an **add** line under it for a file's path. While you type a path that starts with `/` or `~`, the names of its folder that start with its last part are listed under the line: folders for the folder, and folders and the files a Files connection reads for the add line. :key[Ctrl+N] and :key[Ctrl+P] (or :key[Down] and :key[Up]) move, :key[Enter] takes one (a folder lists its own names next, a file is added), and :key[Esc] closes the list. :key[Tab] moves on and never completes. :key[Enter] in the add line with nothing listed adds the path as typed, if it names a file from `/` or `~`.]{omarchy all}
- Under the source, Tabletist says what it found: `4 files · 2.5 GB · CSV,
  Parquet, NDJSON`, and the tables they become.
- A table's name is the file's name without its extension, in lower case,
  with anything but letters, digits and `_` turned into `_`. Two files of
  the same name each take their extension: `orders_csv`,
  `orders_parquet`. A `.duckdb` file is a schema, its tables inside it.
- **Reading CSV**, closed until you open it, says how the connection's
  CSV and TSV files are read: **Header row** (Detect, Yes, No),
  **Delimiter** (Detect, `,`, `;`, Tab, `|`; a `.tsv` file is always
  read with a tab) and **Column types** (from the first 20,000 rows, from
  all rows, which is slower, or everything as text). Closed, it says the
  three on one line, and how many overrides there are. A change for one
  file, such as a column read as text, shows under them with
  **Reset**:look[ (`R` in the Omarchy look, on the override's row)]{omarchy all}; for now an override
  is written in `connections.toml` (see [The connections
  file](/connections-file/)).
  A connection that is open keeps reading its files as it did when it
  opened, Reconnect included: close it and open it again from the
  connections list to read them with the new settings.
- **Join with saved connections**, closed until you open it, lists your
  saved PostgreSQL, MySQL and SQLite connections. Tick one to attach it:
  its tables are then in the Files connection too, under a name of its
  own, so one query can join a file to them (`SELECT … FROM returns r
  JOIN bookshop_development.publishers p ON …`). The name is its
  database's (a SQLite file's name without its extension) and you can
  type over it: lowercase letters, digits and `_`, and not a schema the
  connection has already. In the sidebar each attached connection is a
  schema with its environment's badge, listing the tables of its default
  schema (PostgreSQL's `public`, MySQL's database, SQLite's own); its
  other schemas are reached in SQL, as
  `bookshop_development.billing.invoices`. The schema menu lists the
  attached ones after the files' own. In the connections list the row
  says whether its files are "Read-only" or "Editable", and what it
  joins:look[: "Joins Bookshop · dev", with "+1", "+2" for the others (`joins bookshop_development` in the Omarchy look)]{all}:look[: "Joins Bookshop · dev", with "+1", "+2" for the others]{mac win linux}:look[: `joins bookshop_development`, with "+1", "+2" for the others]{omarchy}.
  An attached
  connection is always read-only, even when the files are editable. Its password comes from the keyring,
  from its [password command](#a-password-from-a-command) or from
  [1Password](#a-password-from-1password), as
  the Files connection opens, and its SSH tunnel, if it has one, is
  opened then too; a connection whose password is asked for on every
  connect, or a MySQL one that names no database, cannot be attached. If
  one cannot be attached when the Files connection opens or is tested,
  that says which and why; an SSH host whose key is not trusted yet can
  be trusted from the Test. A MySQL connection reached through an SSH
  tunnel with TLS **verify-full** checks the server's certificate against
  the tunnel's end on this computer, `127.0.0.1`: it can't be attached
  unless its certificate names `127.0.0.1`. PostgreSQL's still checks the
  server's own name. :look[In the Omarchy look each row is a Tab stop, :key[Space] ticks it and :key[Up] and :key[Down] move between the rows.]{omarchy all}
- The first time a Files connection needs DuckDB's reader for Excel,
  PostgreSQL, MySQL or SQLite, DuckDB downloads it, and Test says so
  while it does ("Downloading the PostgreSQL reader for DuckDB…"). Once
  downloaded, it is used offline.
- A new Files connection is **local**, opens read-only, and lets agents
  read. A statement that would read another file on the computer, write
  a file or install anything is refused, and the SQL editor only reads.
  With **Open read-only** off, a file's table is edited in the grid and
  saved: see [Editing files](/editing-files/).
  The box's note says that saving rewrites the whole file, and names
  the largest file a save would write again:look[: "Editing is on. Changes are kept until you save; saving rewrites the whole file, so orders.csv (1.6 GB) is written again in full." The Omarchy look says it on one line in the warning colour: `[ ] editing on · changes wait for :w, which rewrites the whole file (orders.csv 1.6 gb)`.]{all}:look[: "Editing is on. Changes are kept until you save; saving rewrites the whole file, so orders.csv (1.6 GB) is written again in full."]{mac win linux}:look[, on one line in the warning colour: `[ ] editing on · changes wait for :w, which rewrites the whole file (orders.csv 1.6 gb)`.]{omarchy}
  A `.duckdb` file
  is never written again in full: its tables are changed in place
  ([Edit a .duckdb file](/editing-files/#edit-a-duckdb-file)),
  so with one the note adds :look["; .duckdb files are changed in place." (on Omarchy `; .duckdb files change in place`), and with only those it says "Editing is on. Changes are kept until you save; .duckdb files are changed in place, in a transaction." (`[ ] editing on · changes wait for :w; .duckdb files change in place, in a transaction`)]{all}:look["; .duckdb files are changed in place.", and with only those it says "Editing is on. Changes are kept until you save; .duckdb files are changed in place, in a transaction."]{mac win linux}:look[`; .duckdb files change in place`, and with only those it says `[ ] editing on · changes wait for :w; .duckdb files change in place, in a transaction`]{omarchy}.
  Agents can query
  the files, never change them, and cannot
  hide tables or mask columns on a Files connection. Its **Agents**
  section is closed, and says the access on one line. Agents reach an
  attached connection only where its own **Agents** setting is **Read**
  with no hidden tables and no masked columns (an administrator's rules
  included): the others are left out of their session, and the section
  names each one and why. Their session takes the least rows per answer
  and statement timeout of the Files connection's and of each attached
  connection it reaches, so agents read no more of one through the
  files than they could directly.
- **Test** reads each file's columns and its first rows, never a whole
  file to the end. With **Column types** from all rows, DuckDB reads a
  CSV in full to find its types, which takes longer on a large file.
  After a Test that read, the CSV, TSV and NDJSON files are read to
  their end in the background while the dialog is open, one at a time:
  the footer adds "checking 2 files…". That is how a value past the
  first rows is found, such as an `N/A` on row 48,112 of a date column.
- A query that needs more memory than DuckDB may use writes the rest to
  a private folder among the system's temporary files, removed when the
  connection closes. On Windows only a connection with **Open read-only**
  off does: one opened read-only, and every program's, keeps to memory, so
  there a very large sort, join or `GROUP BY` can fail for want of it.
- A file that cannot be read makes the Test **partial**: the footer says
  "Read 3 of 4 files · returns.csv failed" (with several, how many), and
  a banner over it names the file, the row, the value and the column.
  For a value its column cannot take it offers three fixes: **Read
  returned_at as text**, **Read 'N/A' as empty** (that value becomes
  NULL in that column) and **Skip returns.csv**; for anything else, such
  as a row with more values than the others or a line of NDJSON that is
  not JSON, it offers to skip the file. :look[In the Omarchy look `t`, `e` and `s` run them.]{omarchy all}
  Each fix is an override under Reading CSV, and the Test
  runs again; it is saved with the connection. A file that cannot be
  opened at all, a file in a folder Tabletist is not allowed to read, or
  a listed file that is gone, still stops the connection from opening:
  Test shows it as partial, with its fixes. The Excel reader is
  downloaded the first time a connection opens an Excel file.
- The same banner shows on a table's view when its rows cannot be read
  while you browse: a page, a sort or a filter that reaches a row such
  as 48,112 says which file, row, value and column, in place of the
  error card, with the same fixes. :look[In the Omarchy look `t`, `e` and `x` run them, and `s` still shows the structure.]{omarchy all}
  A fix is saved with the
  connection at once and the connection opens again with it: its tabs
  stay and the table reads again. **Skip** closes the table's tab, and
  the table leaves the sidebar. Reset under Reading CSV in the
  connection's dialog takes a fix off.
- On macOS, a folder that macOS's privacy settings have not let
  Tabletist open (one in Documents, Desktop or Downloads, or on an
  external disk, until you allow it) makes the Test fail with "Can't read
  ~/Data/bookshop-exports. macOS hasn't allowed Tabletist to open this
  folder." and **Open Privacy & Security**, which opens System Settings
  at Privacy & Security › Files and Folders. Opening the connection says
  the same on its window, with the same button first. macOS keeps what
  you allow there, so Tabletist keeps no bookmark of the folder.
- The SQL editor runs DuckDB's SQL, and the Structure view shows each
  file's path, size and format beside its columns, and what it is read
  with.
- A connection has no URL: paste a folder's or a file's path into the
  **URL** field of a new connection instead, and it becomes a Files
  connection over it. A SQLite database's path (`.db`, `.sqlite`,
  `.sqlite3`, `.db3`) opens as SQLite.

## Connection URLs

The **URL** tab of the dialog:look[ (`u` in the Omarchy look)]{omarchy all} takes a connection
URL and fills the fields from it. A password in the URL moves to the
password field.

```text
postgres://app@db.example.com:5432/shop?sslmode=verify-full
mysql://app@127.0.0.1:3306/shop
sqlite:///home/me/data/shop.db
bigquery:my-project?credentials=/home/me/keys/reader.json
rediss://reader@cache.example.com:6380/2
clickhouse://reader@ch.example.com:8443/shop
redis-cli -h cache.example.com -p 6380 -n 2 --user reader --tls
```

- The schemes are `postgres://`, `postgresql://`, `mysql://`, `mariadb://`,
  `sqlite:`, `bigquery:`, `redis://`, `rediss://` and `clickhouse://`. An
  `http://` or `https://` address is read as [ClickHouse](#clickhouse) in
  this field only. A `redis-cli` line
  is read too: its `-h`, `-p`, `-n`, `-a`, `--user`, `--pass`, `--tls`,
  `--cacert`, `--cert`, `--key` and `-u`.
- `sslmode` (also `ssl-mode` or `ssl_mode`) sets the SSL mode, and
  `sslrootcert` (also `ssl-ca`) the CA certificate. For BigQuery,
  `credentials` sets the key file. Other parameters are ignored, but a
  ClickHouse URL with one Tabletist does not know is refused.
- A URL cannot be given on the command line.

## BigQuery

A BigQuery connection names a **Project**, the Google Cloud project its
queries are billed to, and how it signs in:

- **Key file:** a service-account key (JSON). The file stays where it is,
  and the connection keeps its path.
- **Left empty:** Google Cloud's application default credentials. These
  are the file `GOOGLE_APPLICATION_CREDENTIALS` names, else the one
  `gcloud auth application-default login` saved, else the service account
  of the Google Cloud machine Tabletist runs on.

The sidebar lists the project's datasets as schemas, with their tables
and views. A BigQuery connection always opens read-only, whatever
[Open read-only](#open-read-only) says: BigQuery has no transactions, so
Tabletist runs only statements it can tell are reads. Rows cannot be
edited, and a table has no DDL view. Agents can read a BigQuery
connection only while it hides no table and masks no column.

## Redis

A Redis connection is to a standalone server (Redis, or one that speaks
its protocol: Valkey, KeyDB, Dragonfly), with TLS and an SSH tunnel as
for the others. Sentinel, Cluster and Unix sockets are not supported.

- **Database:** the one the window opens on, 0 to 15. After a Test the
  list says what each holds ("0 · 1,204 keys"), and lists every database
  where the server has more than 16 and the user may ask how many.
- **Username:** empty signs in as the default user, with the password
  alone. Leave both empty for a server without a password. Tabletist
  signs in with `HELLO 3` where the server has it, else with `AUTH`.
- **Password from** lets you choose the system keyring, **Ask each time**
  or [1Password](#a-password-from-1password). Programs cannot read keys
  through a connection linked to 1Password, even with an earlier approval.
- **Use TLS (rediss://):** the server's certificate is checked against
  the CA certificate, else the system's, and its name unless
  **Verify the server's hostname** is off. A client certificate and its
  key go together.
- **Browsing:** the separator keys are grouped by (`:`), how many keys
  are read at a time (500, 1,000 or 5,000), the pattern of the keys
  listed (`*`), and the most keys held (100,000).

The **URL** tab of a Redis connection stays in step with the fields: it
shows them as a URL, and what you type there fills them. A typed or saved password
appears as dots. With **1Password**, leave the password out of the URL.
Tabletist never includes the reference in the URL.

**Test** says what it reached: "Connected · Redis 7.4.1 · db 0 · 1,204
keys · 2 ms", with "Redis-compatible" after another server's name. A
failure names its cause and keeps the server's code: a wrong password
(`WRONGPASS`), a server that needs one (`NOAUTH`), a server that closed
the connection (it may need TLS), nothing listening, no answer in 10
seconds. A user that may not run `INFO` or `SCAN` connects, and Test
says that its keys can't be listed (`NOPERM`).

### The window

The sidebar lists the database's keys grouped by the separator:
`book:reviews:12` is under `book:` › `reviews:`, a key without it is at
the top, and a group of one key shows as that key. Each key has its type.
A group shows a page of its keys, then a row that shows the next page.
**Filter keys…** takes a pattern (`book:*`) and scans again with it. The
connection's chip switches between databases, listed with their keys.

The keys are listed with `SCAN`, never `KEYS`, so a large database never
blocks the server. `DBSIZE` gives the total first, and the tree grows as
names arrive, with counts that grow ("31+") and **Stop** under it. On
production, Tabletist waits 20 ms between two steps. A database with more
keys than the limit stops there: the groups count what was held ("≈"),
and **Scan all** goes on, after saying how much it would hold. Types are
read only for the keys on screen. Reload scans again from the start;
keys added or removed during a scan may or may not show until then.

A key opens in a tab with its type, size, encoding and expiry, and its
value: a string as text (JSON pretty-printed, a binary one as hex, a long
one cut at 256 KiB), a hash, list, set, sorted set or stream as a table
read a page at a time, a RedisJSON value as JSON. **Copy value** copies
the string, or the rest as JSON; **Copy key** copies its name.

### Read-only

This version only reads, so **Open read-only** is on for a Redis
connection and cannot be turned off. Every command Tabletist sends is
checked against a list, and any other is refused before it reaches the
server: `AUTH`, `HELLO`, `PING`, `INFO`, `SELECT`,
`DBSIZE`, `SCAN`, `HSCAN`, `SSCAN`, `TYPE`, `PTTL`, `MEMORY USAGE`,
`OBJECT ENCODING`, `GET`, `GETRANGE`, `STRLEN`, `HGETALL`, `HLEN`,
`LRANGE`, `LLEN`, `SCARD`, `ZRANGE`, `ZCARD`, `XRANGE`, `XLEN`,
`JSON.GET`, `JSON.TYPE`, `CONFIG GET databases` and
`CLIENT SETNAME tabletist` (so `CLIENT LIST` names it). For the server
itself to refuse writes, sign in as an ACL user without write permission.

### Let programs read keys

Scripts and [agents](/agents/) read none of a Redis connection's keys
until you choose which. Under **Programs**, in the connection's editor:

1. Choose what programs read. **Names** gives key names, types, lengths
   and expiry. **Names and values** also gives a part of what a key
   holds. **Off** gives nothing, and the connection does not exist to
   them.
2. Add the prefixes programs may read, such as `session:`. A key is
   readable when its name begins with exactly those characters. `*` and
   `?` are characters like any other, capital letters matter, and there is
   no way to write "every key". End a prefix with the separator:
   `session` also covers `sessions-admin:1`, and the editor says so. At
   most 32, and none inside another.
3. Set how much one call takes, if the defaults do not suit: 100 keys a
   page, 10 seconds, and for a preview 50 elements and 16 KB.
4. Save. Tabletist shows the server, the database, the user, the
   prefixes and the limits, and asks. **Let programs read these keys**
   puts exactly that in force. Cancel leaves it asked for and not given.

The prefixes hold for one database of one server, as the connection signs
in now. Change the server, the database, the user, TLS or the tunnel, and
programs read nothing until you confirm again. So it is with a wider
access, another prefix or a higher limit: what you confirmed before stays
in force, and the rest waits in **Settings › Agents & CLI**, whose
**Review** opens [Review programmatic access](/agents/#review-programmatic-access), which
says why. A change made in `connections.toml` by hand or by a program
waits there too, and **Keep all** does not keep it. It needs the
[system keyring](/agents/#without-a-keyring).

Taking away needs no question. A prefix removed, **Off**, the
**Allow programmatic access** switch and deleting the connection each hold
from the next call on, and end a listing under way.

A name with characters that hide or look like others is shown in quotes
with those characters written out (`"\u{0441}:"`), and one that is no text
as `base64`. A prefix that is no text can be given only
[in the file](/connections-file/).

[Redis keys](/command-line/#redis-keys) has the commands. Nothing a
program sends reaches Redis as a command: Tabletist builds each one,
matches patterns itself, and checks every name before it tells it.

### The rights the Redis user needs

Sign in as a user of its own that can only read, and only these keys, so
that Redis keeps the same line. What each command of Tabletist's sends:

| For | Redis commands |
| --- | --- |
| Connecting | `HELLO`, and `SELECT` for a database other than 0 |
| `tabletist keys` | `SCAN` |
| `tabletist ttl` | `PTTL` |
| `tabletist inspect` | `TYPE`, `PTTL`, `STRLEN`, `HLEN`, `LLEN`, `SCARD`, `ZCARD`, `XLEN` |
| Values | `GETRANGE`, `HSCAN`, `LRANGE`, `SSCAN`, `ZRANGE`, `XRANGE` |

```
ACL SETUSER tabletist on >a-long-password ~session:* ~cart:* +hello +select +scan +pttl +type +strlen +hlen +llen +scard +zcard +xlen +getrange +hscan +lrange +sscan +zrange +xrange
```

The browser in the window needs more: the list under
[Read-only](#read-only). `SCAN` names every key of the database to
whoever may run it, whatever keys the user is limited to, which is why
Tabletist checks each name too. A right that is missing is said to the
program as `denied_by_server`.

## ClickHouse

Browsing and SQL are on the main branch and wait for a release: until
then the window shows the server alone.
[Build from source](/build-from-source/) to use them now.

Tabletist only reads ClickHouse, and **Open read-only** is always on. The
sidebar lists the tables, views, materialized views and dictionaries of one
database, and its schema menu switches to another.

- **Rows:** a table opens on a page of them, to sort, filter, count and
  copy. [ClickHouse tables](/browsing-data/#clickhouse-tables) says what is
  different from the other databases.
- **SQL:** scripts whose every statement is one that reads.
  [SQL on ClickHouse](/sql-editor/#sql-on-clickhouse) lists the statements
  and functions that run.
- **Structure:** the engine, the table's comment, and each column's type as
  ClickHouse writes it, its default and its comment. A default that starts
  with `ALIAS`, `MATERIALIZED` or `EPHEMERAL` is of a column of that kind.
  Under **Indexes** are the sorting key as `ORDER BY`, the primary key as
  `PRIMARY KEY`, and the skipping indexes. None of them is unique: a
  ClickHouse primary key allows duplicates.
- **DDL:** what `SHOW CREATE` returns. ClickHouse masks passwords it
  recognizes there, but the text can still hold sensitive values, in a
  comment or a URL for example. Read it before you share it.

There are no edits, no imports, no **Format**, **Explain** or **Ask**, and no
saved queries on ClickHouse. [Agents](/agents/) and scripts get nothing of
the connection: the command line does not list it.

With no tab open the window shows the server: its version and time zone,
whether the session is encrypted, and when it was last checked. **Check
again** asks it once more. After an idle session was closed, the button is
**Reconnect**. :key[Mod+R]{omarchy="`R`"} reads the table in front again. In
the sidebar it reads the list of databases again, and with no tab open the
server too.

- **Port:** Tabletist speaks ClickHouse's HTTP interface, not the native
  protocol of port 9000. The port is 8123 with `disable` and `prefer`, and
  8443 with the other [SSL modes](#tls). Changing the mode in the dialog
  moves a port left at its default, and leaves one of your own.
- **Database**, **User:** left empty, the user's default database and the
  user `default`.
- **SSL mode:** a new connection in the dialog starts with `prefer`, which
  goes on without encryption where the server has none. A URL never means
  `prefer` unless it says so.
- **SSH tunnel:** as for the other servers. TLS still checks the database
  server's own name, not the tunnel's.

### One server

Use a single server. If two servers answer, Tabletist refuses the
connection: "this address leads to more than one ClickHouse server;
connect to one of them, not to a load balancer". It compares what the
connections it opens are told, so an address whose other servers did not
answer it can still pass.

### The rights the ClickHouse user needs

The user must be able to see its own statements in `system.processes`,
which is how Tabletist makes sure that one it stopped has ended:

```sql
GRANT SELECT ON system.processes TO tabletist
```

| Refused with | Because |
| --- | --- |
| "the user may not read system.processes" | The grant above is missing |
| "ClickHouse does not show this user its own statements" | A row policy on `system.processes` hides them |
| "the user's settings profile sets readonly" | The profile has `readonly` 1 or 2. Tabletist sends `readonly = 1` with every statement itself, and such a profile takes no settings with it. Use a user whose profile does not set it, and limit that user with grants |
| "the server has no such database" | The **Database** is not on the server |

To show a table's rows and run SQL on it, the user needs `SELECT` on it:

```sql
GRANT SELECT ON bookshop.* TO tabletist
```

The sidebar and the structure hold what the server shows this user. A user
who may read some columns of a table sees those in **Structure**, with a
line that others may be missing. **Rows** then shows an error and no row:
name the columns in the SQL editor instead. The list of skipping indexes needs
`GRANT SELECT ON system.data_skipping_indices`, and **DDL** needs
`GRANT SHOW COLUMNS` on the whole table.

A list or a result too large for the limits of the user's settings profile
is an error, never a part of it. So is a name that is not UTF-8.

### What stays with the server

Every statement goes with ClickHouse's `readonly = 1`, and the SQL you type
is checked before it is sent. Some things only the server can hold to:

- **What a table or a view reads.** Tabletist checks your statement, not
  what stands behind a name in it. A view can call any function, and a table
  of an engine such as `URL`, `S3` or `MySQL` reads another server. Grant the
  user only what it may reach, and connect to a server whose administrators
  you trust: whoever may change its views or functions decides what a name
  there reads.
- **What a query costs.** Tabletist sets no limit on the server's memory,
  threads or bytes read. Set them in the user's settings profile, with
  `max_memory_usage` and `max_bytes_to_read` for example. The profile must
  let the user's other settings change: one that fixes those Tabletist reads
  with is refused.

### ClickHouse URLs

| URL | SSL mode | Port, where the URL has none |
| --- | --- | --- |
| `clickhouse://host` | `disable` | 8123 |
| `clickhouse://host:8443` | `verify-full` | |
| `clickhouse://host?sslmode=prefer` | `prefer` | 8123 |
| `clickhouse://host?sslmode=require` | `require` | 8443 |
| `http://host` | `disable` | 8123 |
| `https://host` | `verify-full` | 8443 |

`sslmode` and `sslrootcert`, in any spelling [above](#connection-urls), are
the only parameters. Any other is refused, and so is a mode that `http://`
or `https://` contradicts. A port in the URL is kept, 80 and 443 too. Write
`@`, `#`, `/` or `?` in a password as `%40`, `%23`, `%2F` or `%3F`.

### When the server changes

A ClickHouse password goes with the server, the port, the user, the TLS
settings and the tunnel it was given for:

- Change any of them in the dialog, and the saved password is not sent.
  Type it again. For a linked password, use **Choose password…** to confirm the field again.
- A saved [password command](#a-password-from-a-command) is not run either:
  Test and Save empty its field and ask for it again. Enter the same
  command to use it for the new server.
- A URL that changes the server, the user, TLS or the CA certificate drops
  the password and the command already in the form. One with a password
  uses its own, and `user:@host` means no password. If **1Password** is
  selected, remove the password from the URL before filling the form.

## TLS

The SSL modes are libpq's:

| Mode | PostgreSQL and ClickHouse | MySQL |
| --- | --- | --- |
| `disable` | No TLS | No TLS |
| `prefer` (the default) | Encrypts when the server can. The certificate is not checked | The same |
| `require` | Encrypts. The certificate is not checked, unless you give a CA certificate | Encrypts. The certificate is not checked |
| `verify-ca` | Checks the certificate against your CA certificate, which is required | Not available yet |
| `verify-full` | Checks the certificate and the host name, against your CA certificate or the system's | Checks the certificate and the host name, against your CA certificate or the system's |

In a URL, `allow` is read as `prefer`. The default is the dialog's: a
[ClickHouse URL](#clickhouse-urls) without a mode has rules of its own.

The CA certificate file can be PEM (`.pem`, `.crt`) or one certificate
in binary DER, as most `.cer` files are.

Unless the mode checks the certificate, someone on the network between
you and a remote server can read the password. To prevent that, use
`verify-full` or an SSH tunnel. The dialog warns you when this applies.

A MySQL server can ask for the password in plain text
(`mysql_clear_password`), as AWS RDS IAM authentication does: give
`aws rds generate-db-auth-token` as the connection's
[password command](#a-password-from-a-command), with the connection's
own host, port and user, or type its token as the password. Tabletist
sends it only over an encrypted connection. Choose `require` or
`verify-full`; with `disable`, or when `prefer` finds no TLS, the
connection fails instead.

## SSH tunnels

Tick **Connect through SSH tunnel** and Tabletist reaches the database
through an SSH server. You can sign in to that server with:

- **Password.**
- **Key file.** An encrypted key asks for its passphrase.
- **Agent.** Your running SSH agent, including
  [1Password's](#beside-1passwords-ssh-agent).

### ~/.ssh/config

Tabletist reads `~/.ssh/config`. Type a host alias as the **SSH host**, or
pick one from the list, and the rest is filled in from the file. A value
you type wins over the file.

| Directive | Used for |
| --- | --- |
| `Host` | Aliases and patterns, with `*`, `?` and `!` |
| `HostName` | The server to connect to |
| `Port`, `User` | The port and the login name |
| `IdentityFile` | The key file. The first one is used |
| `IdentityAgent` | The agent's socket. This is how 1Password is found |
| `ProxyJump` | The jump hosts the tunnel goes through |
| `ProxyCommand` | A command the tunnel goes through |
| `Include` | Other files to read |

Without an `IdentityAgent`, the agent is the one in `SSH_AUTH_SOCK`. On
Windows it is the OpenSSH agent, then Pageant.

`Match` blocks are ignored.

### ProxyJump and ProxyCommand

A host with a `ProxyCommand` is reached through that command, as `ssh`
reaches it: Tabletist runs it in your shell and talks to the SSH server
over its input and output. On Windows, Tabletist starts the command's
program itself with no shell in between, as Windows' own `ssh` does. It takes the tokens `%h`
(the host name), `%p` (the port), `%r` (the user), `%n` (the host as you
typed it) and `%%`. A host name or user with a space, a quote or another
character the shell would read is refused rather than put into the
command. Started from the Dock on macOS, the command has the `PATH`
macOS gives apps, not the one your shell sets up: if a program is not
found, write its whole path (`/opt/homebrew/bin/cloudflared`).

A host with a `ProxyJump` is reached the way `ssh` reaches it: Tabletist
runs `ssh -W` through the jump hosts. The jump hosts are logged in to by
your `ssh`, with its config, your agent and its `known_hosts`, so a jump
host you can reach from a terminal works here too. They cannot ask for a
password or for trust in a new key: connect to each one from a terminal
once first. The `ssh` command has to be installed and on the `PATH`.

Either way, the SSH server at the end is logged in to with the method you
chose, and its key is checked against Tabletist's trusted keys, as for a
direct connection. The login through a proxy has two minutes, time
enough to approve an agent's prompt. If the command fails, or the login
runs out of time, the error shows the last lines the command wrote.

### Host keys

The first time you connect to an SSH server, Tabletist shows its key's
fingerprint and asks **Trust this SSH host?** Compare the fingerprint
with the server's before you trust it.

Trusted keys are kept in Tabletist's own `known_hosts.json`, not in
OpenSSH's `known_hosts`. If a server's key changes later, Tabletist
refuses to connect, because that can mean someone is intercepting the
connection. If the key really did change:

1. Quit Tabletist. It reads the file when it starts and writes it when
   you trust a host, so an edit made while it runs can be lost.
2. Open [`known_hosts.json`](/files-and-command-line/)
   and remove the server's entry from `hosts`. Keep the file valid JSON:
   the last entry has no comma after it.
3. Start Tabletist and connect. It asks about the new key.

If the file cannot be read, Tabletist leaves it as it is and trusts no
new host until it is fixed.

## Passwords

Tabletist never writes passwords to its own files. For PostgreSQL, MySQL,
MariaDB, Redis and ClickHouse, choose **Password from** in the connection
dialog.

- **Keychain** (**Keyring** on Windows and Linux): the password is kept in
  the system keyring. That is the Keychain on macOS, Credential Manager on
  Windows, and the Secret Service (GNOME Keyring, KWallet) on Linux.
- **Ask each time:** Tabletist asks for the password when you connect, and
  remembers it only for that connection tab.
- **Command** (except Redis) runs a program to get the password. See
  [a password from a command](#a-password-from-a-command).
- **1Password:** it is read from 1Password: see
  [a password from 1Password](#a-password-from-1password).

An SSH password and a key's passphrase have a keyring
checkbox instead: ticked, they are kept there; not ticked, they are asked
for.

A password typed in the connection dialog goes to the keyring when you
save the connection. One typed when Tabletist asks for it is saved only
after the server accepted it. The same goes for an SSH password and a
key's passphrase.

When you edit a connection whose password is in the keyring, the
Password field is empty and says it is saved there. To connect without a
password (a server with trust or peer authentication), put the cursor in
that field and press :key[Backspace] or :key[Delete]: the note goes, and the
connection is saved as needing no password (`password = "none"`), with
its keyring entry deleted. **Test** then tries the server with no
password. Type a password instead to replace the saved one.

When the keyring has no password for a connection, Tabletist asks for
one. If you leave it blank and the server accepts that (trust or peer
authentication), the connection is saved as needing no password
(`password = "none"`), and Tabletist and agents connect without asking
from then on. Should the server start asking for a password, Tabletist
asks you for it again, and saves it in the keyring once it is accepted.

### A password from a command

Some databases log in with a token that expires in place of a password:
Google Cloud SQL's IAM authentication (`gcloud sql generate-login-token`,
an hour), AWS RDS's (`aws rds generate-db-auth-token`, 15 minutes), Azure
Database for PostgreSQL with Microsoft Entra ID
(`az account get-access-token --resource-type oss-rdbms --query accessToken -o tsv`).
For these, choose **Command** under **Password from** on a PostgreSQL, MySQL or
ClickHouse connection, and write the command in the **Password command** field
that takes the password field's place:

```text
/opt/homebrew/bin/gcloud sql generate-login-token
```

AWS's needs the server and the user the token is for, the same host,
port and user as the connection's fields:

```text
/opt/homebrew/bin/aws rds generate-db-auth-token --hostname shop.abc123.eu-west-1.rds.amazonaws.com --port 3306 --username app --region eu-west-1
```

Tabletist runs it before each new connection to the database: when the
connection opens, on **Reconnect**, when a session closed for being idle
is opened again, for **Test**, when a Files connection that attaches it
opens, and for each session an agent opens. What it prints is the
password, without the line ending after it, so a reconnect after the
token expired gets a new one. Nothing is kept in the keyring, and an
agent can use the connection, unlike one whose password is asked for on
every connect.

- The command is its words, split at spaces; put a word with spaces in
  `"double"` or `'single'` quotes. It is not run through a shell, so
  `|`, `>` and `$VARIABLES` mean nothing to it: for those, write
  `sh -c '…'`. A backslash is an ordinary character.
- It gets nothing on its input and may take 30 seconds. It must print
  one line, and end without a failure.
- On macOS, Tabletist opened from the Finder or the Dock finds programs
  only in the system's own folders: give the command's whole path, as
  `which gcloud` prints it in a terminal. On Windows, name a `.cmd` or
  `.bat` program with its extension: `gcloud.cmd`.
- What it prints is sent to the server and nowhere else: it is not kept,
  logged or shown.

When the command fails, the connection says **The password command
failed**, why (the status it ended with, or that it printed nothing, or
took too long), and the last line it wrote to its error output, which is
where `gcloud`, `aws` and `az` say what to do. Nothing asks for a
password: fix what it says, or the command, and **Reconnect** runs it
again. An agent is told Tabletist could not open the connection, and to
open it in Tabletist to see why; the reason, without that line, goes to
Tabletist's log.

### A password from 1Password

PostgreSQL, MySQL, MariaDB, Redis and ClickHouse connections can read their passwords from
[1Password](https://www.1password.dev/cli) each time it connects. Tabletist
keeps where the password is, not the password.

#### Set up 1Password

You need the 1Password desktop app and its command line, `op` (version 2):

1. Install both, as
   [1Password's guide](https://www.1password.dev/cli/get-started) says for
   your system.
2. In the 1Password app, open **Settings › Developer** and turn on
   **Integrate with 1Password CLI**. On Windows, turn on Windows Hello in
   the app first. On Linux, first turn on **Unlock using system
   authentication** in **Settings › Security**; it needs PolKit and an
   authentication agent running in your desktop.
   [1Password's page on the integration](https://www.1password.dev/cli/app-integration)
   has the steps.

Tabletist starts `op` only from the places its installers and packages put
it, and does not look through your `PATH`:

| System | Where `op` may be |
| --- | --- |
| macOS | `/opt/homebrew/bin`, `/usr/local/bin` |
| Windows | `C:\Program Files\1Password CLI`, WinGet's folders for the computer (`C:\Program Files\WinGet\Links`) and for you (`%LOCALAPPDATA%\Microsoft\WinGet`) |
| Linux | `/usr/bin`, `/usr/local/bin`, and on NixOS `/run/wrappers/bin` and `/run/current-system/sw/bin` |

An `op` anywhere else, such as in your home folder on macOS or Linux, is
not found.

#### Choose the password

1. Under **Password from**, choose **1Password**. The picker opens automatically
   for a new link. To change an existing link, click **Choose password…**.
2. Choose your account, vault and item. Type in the search box to narrow
   the current list. **Back** returns to the previous list.
3. Select the password field and click **Use this field**. Check the names
   in the form, then click **Test access** to check the link.

Tabletist shows the names you chose while the form is open. It saves only
the account ID and field reference when you save the connection. When you
edit the connection later, **1Password field linked** means a reference is
present. Opening the form does not contact 1Password.

**Cancel** stops the current request and leaves your connection details in
place. **Choose password…** opens the picker again.

A hidden field whose ID cannot stand in a secret reference, or that the
reference would not tell from another field of the item, is not listed.
1Password ignores upper and lower case there.

#### Enter a reference manually

If you already have a reference, close the picker and check **Enter manually**
to view or edit the two fields.

- **1Password account:** the account's UUID, 26 letters and digits. It is
  the `account_uuid` that `op account list --format=json` prints, not the
  sign-in address.
- **Secret reference:** where the password is, as `op://vault/item/field`
  or `op://vault/item/section/field`. In the 1Password app, the menu beside
  a field has **Copy Secret Reference**; leave out any quotation marks
  around it. A name with other characters than letters, digits, spaces,
  `-`, `_` and `.` needs its ID in place of the name. A reference with a
  query (`?attribute=…`) or a variable in it is refused.
  [1Password's page on references](https://www.1password.dev/cli/secret-reference-syntax)
  has the syntax.

For a Bookshop item in a vault of the same name, they are:

```text
BOOKSHOPBOOKSHOPBOOKSHOP22
op://Bookshop/Orders database/password
```

[`connections.toml`](/connections-file/) can hold
the same two.

**Test access** asks 1Password for the password and says only whether it
gave one. It does not reach the database: **Test** does that. While
1Password waits for you, **Cancel** beside it gives up.

#### When 1Password is asked

Tabletist reads the password again for each new connection to the database:
when you open the connection, on **Reconnect**, for **Test**, for an
export, when a session closed for being idle is opened again, and when a
[Files](#files) connection that attaches it opens. How often 1Password asks
you to allow that is its own to decide: see
[how its authorization works](https://www.1password.dev/cli/app-integration-security).
While 1Password is asked to open an idle session again, **Cancel** gives up
and keeps the tabs as they are.

Tabletist never asks for the password as it starts. A window that **On
launch** opens on such a connection says so, and waits for you to press
**Reconnect**.

If 1Password does not give the password, or the server refuses it, the
connection fails and says why. Tabletist does not fall back to another
password, or ask you to type one.

#### Change the password

When you rotate the password, change it on the server and in the same field
of the item. Tabletist has nothing to update: the next connection reads the
new one, and sessions already open go on with the login they have. Until
both are changed, a new connection fails: press **Reconnect** once they
are.

**Choose password…** uses the IDs of the vault, the item and the field, which stay
the same when you rename them. A reference you wrote with names stops
working when one of them is renamed. Moving the item to another vault, or
making a new item for the new password, needs **Choose password…** again.

#### More than one account

Each connection names its own account, so two connections can read from
your work and your personal account. 1Password asks you to allow each
account separately.

An account that two people are signed in to on this computer cannot be
chosen. A connection keeps the account's UUID and not whose sign-in it is,
so 1Password could answer as either of them. Keep one of them signed in. If
you type that account's UUID by hand, Tabletist cannot tell, and 1Password
decides whose sign-in it uses.

#### Agents, the command line and Files

A connection with its password in 1Password is only for you, in Tabletist's
window:

- The [command line](/command-line/), [agents](/agents/), the MCP server
  and the background service do not get it: to them it does not exist,
  whatever its **Agents** setting says and whatever you approved before.
  That goes for reading, published queries and proposed changes. Moving a
  connection to 1Password ends the sessions they have on it and revokes
  the changes waiting for you.
- A [Files](#files) connection that attaches one is not theirs either: all
  of it, its own files too. For agents, make another Files connection that
  does not attach it.
- The [standalone command line](/standalone-command-line/) reads neither
  your connections nor 1Password. It takes its passwords from its own
  files, as before.

To let agents read the database, make another connection for them, with a
database user that may only read what they need, and its password in the
keyring or from a [password command](#a-password-from-a-command).

#### Beside 1Password's SSH agent

[1Password's SSH agent](https://www.1password.dev/ssh/agent) is a separate
feature with a switch of its own, and a connection can use either or both.
It signs in to the server of an [SSH tunnel](#ssh-tunnels) with a key that
stays in 1Password, when the tunnel signs in with **Agent**. A password for
the tunnel or a key file's passphrase is not read from 1Password.

What this page says of who may ask for the password does not hold for SSH
keys. A connection with its password elsewhere and such a tunnel opens as
any other: at start, and for the agents you let use it. 1Password may then
ask you to allow the key.

#### What Tabletist reads from 1Password

- **Lists** hold names and IDs: accounts with their sign-in addresses and
  emails, vaults, items and fields. They are on screen while you choose.
  Only the name of the item you start a connection from is kept, as the
  connection's name.
- **An item's fields** come from `op item get` as JSON. That answer has the
  whole item in it, so it can hold the password and other secrets in plain
  text. It is in Tabletist's memory while it is read. Tabletist keeps the
  fields' names and IDs and, to start a connection, the type, server, port,
  database and username. It discards every other value before anything
  reaches the window, and never writes the answer to a file or a log.
- **The password** is read with `op read` when a connection opens or you
  press **Test access**. It goes to the database server, or is discarded
  after **Test access**. It is not saved, logged or shown.

What is discarded is let go of, not overwritten: a program that can read
Tabletist's memory could still find it for a while.

Tabletist saves the account's UUID and the secret reference in
[`connections.toml`](/connections-file/). They are not the password, but
the reference can hold the names of a vault and an item.

`op` is started without a shell, with nothing on its input, and its error
output is not read. It gets none of the `OP_…` variables Tabletist was
started with, so a service account, a Connect server or a session in them
is not used. It has 30 seconds, your answer included, and is stopped when
you cancel or close the window. The account's UUID and the reference are on
its command line, where other programs you run can see them while it runs.

:::caution
The password goes to the server the connection names. A program that can
edit `connections.toml` can change the server and leave the reference, as
it can with a password in the keyring. Check the server before you allow a
request you did not expect, and use **verify-full** under [TLS](#tls), so
that only a server with the right certificate gets the password.
:::

#### If it does not work

| What it says | What to do |
| --- | --- |
| The 1Password command line, op, was not found | Install `op`, or move it to one of [the places Tabletist looks in](#set-up-1password). A terminal can find one elsewhere through its `PATH`; Tabletist does not |
| The 1Password command line could not start | Read the reason beside it: `op` may be damaged, or not yours to run. Install it again |
| No accounts | Sign in to the 1Password app, and turn on **Integrate with 1Password CLI**. The account has to be in the app, not only added to `op` by hand |
| 1Password did not give the password, or did not show the list | Unlock 1Password and allow the request. Check that the integration is on, and that the vault, the item and the field are still there and named as the reference has them |
| 1Password did not answer within 30 seconds | Look for its prompt behind other windows, answer it, and try again. On Linux, check that a PolKit authentication agent is running |
| The field in 1Password is empty, or cannot be a password | Choose another field. A password is text of at most 64 KB |
| 1Password's answer could not be read | Update `op`, then try again |
| Tabletist does not ask 1Password as it starts | Press **Reconnect** |
| The server refuses the password | The item and the server do not have the same one: see [Change the password](#change-the-password) |

Tabletist gives one message for a locked app, a refused request and a
missing item, since it does not read `op`'s own error. To see that, run the
same thing in a terminal, which asks for your permission again and does not
print the password (in PowerShell, end it with `| Out-Null` instead):

```sh
op read --account BOOKSHOPBOOKSHOPBOOKSHOP22 "op://Bookshop/Orders database/password" > /dev/null
```

1Password has
[its own list of problems](https://www.1password.dev/cli/app-integration#troubleshooting)
with the integration, such as macOS keeping a program from the 1Password
app's data.

### Start from a 1Password item

**From 1Password…** at the top of a new connection:look[ (`p` in the Omarchy look)]{omarchy all}
fills in the form from a Database item, once
[1Password is set up](#set-up-1password). Choose
an account, a vault and an item, check where it leads, and **Fill in the
form**. Change what you like: nothing is saved, tested or connected until
you do it. A form you have already entered something in is kept as it is:
save or cancel it first, then start a new connection. Its **Type** alone
does not count.

The form gets the item's details: its type, server, port, database and
username, and the place of its password. It does not get the password.
Tabletist ignores connection options, notes and fields you added, so TLS,
SSH, agents' access and everything else start as in any new connection.
What the item leaves out stays empty, but for the port, which is then the
type's usual one. See
[what Tabletist reads from 1Password](#what-tabletist-reads-from-1password).

The connection does not follow the item afterwards: when the item gets
another server or username, change the connection too. Only the password is
read again. Two connections from one item, or from items of one name, are
separate connections.

An item is refused, with the reason, when:

- its type is missing or is not PostgreSQL, MySQL, MariaDB, Redis or ClickHouse,
- its server is not a plain host name or IP address, such as
  `http://localhost` or a URL with a password in it,
- its port is not a number from 1 to 65535,
- its database is a connection string, or its database or username has
  characters that do not show,
- it has more than one field for the same setting.

For Redis, enter a non-negative database number or leave it blank for
database 0. For ClickHouse, port 8443 selects **verify-full**. Check the
TLS settings before testing, particularly if you use a custom port.

Only items of 1Password's **Database** category are listed. For a password
kept in another one, such as a Login, fill in the connection and use
**Choose password…**.

## Agents

What scripts and AI agents may do on a connection, through the
[command line](/command-line/) (or `tabletist mcp`, the
deprecated MCP server). Every
connection starts with agents **Off**: they do not see it at all. A new
[Files](#files) connection starts with **Read**, and with **Off** on
production.
**Read** lets them read it, in read-only transactions, while
programmatic access is on. **Published queries** lets them run only the
[queries you published](/saved-queries/) on it: see
[access levels](/agents/#access-levels).

- In the picker, the **Agents** column says each connection's access, and
  its "…" menu changes it. Its **Tables, columns and limits…** opens the
  connection's **Agents** section, and **Show Agents tab** shows its
  Agents tab.
- In the connection's form, the **Agents** section has the access,
  **Tables**, **Masked columns**, **Rows per answer** (1 to 5000, 500 at
  first) and the **Statement timeout** in seconds (1 to 60, 10 at first).
- **Tables** is **All**, **All except** or **Only**. With **All except**,
  agents may read every table but the ones listed; with **Only**, the ones
  listed and no others, so that a table made later is hidden too. **Add table…** opens
  a field for a name, `customers` or `sales.customers`: :key[Enter] adds it and
  leaves the field open for the next, :key[Esc] closes the field, and **×**
  takes a name out. While a window of the connection is open, the field
  lists the tables its sidebar has loaded that match what you type: :key[Up] and
  :key[Down] move in the list, and :key[Enter], :key[Tab] or a click adds the one chosen. A
  listed name that the loaded schemas show is not a table is marked **not
  in this database**, and under **All except** agents may not use the
  connection until it is taken out or put right. A name in a schema the
  sidebar has not loaded is not marked. A name still in the field when you save, or choose
  another of the three, is added with the rest. Each of the two lists is kept while you try the other, and
  what you save is the one chosen. Agents are told the names in the list,
  never what is in the hidden tables: not their rows, their columns, or
  the views over them. A function from an extension can still read them;
  for strict isolation, use a database user without access.
- **Masked columns** lists the columns whose values agents get as `•••`.
  **Add column…** opens a field for a table and a column, `orders.email`
  or `sales.orders.email`, which works as Add table…'s does: :key[Enter] adds
  it, :key[Esc] closes the field, **×** takes one out, and one still in the
  field when you save is added. While a window of the connection is open,
  the field lists the tables its sidebar has loaded; :key[Enter] or a click on
  one puts it in the field, and the list then shows its columns, which the
  window is asked for. A masked column that the loaded schemas and fetched
  columns show is not in the database is marked **not in this database**,
  and agents may not use the connection until it is taken out or put
  right. Agents see a masked column's name and type, and a query that
  filters, joins, sorts or computes with it is refused, in any table with
  a column of that name.
- If `connections.toml` hides more tables while the form is open, saving
  a change of yours to them is refused, and the form shows them as they
  are now, for you to make your change again. A change in the file that
  hides less is held until you answer it, and is not in force: a save that
  changes the tables goes through over it, and one that leaves them as
  shown keeps it, still held. Masked columns are kept the same way: if
  the file masks more while the form is open, saving a change of yours to
  them is refused and the form shows them as they are now.
- An Agents tab that says agents can't use a connection has **Allow
  agents…**, which opens that section with **Read** chosen. Nothing
  changes until you save.

The file keeps this in the connection's `[connections.agents]` table: see
[The connections file](/connections-file/).

## Open read-only

A connection with **Open read-only** ticked blocks every write from
Tabletist: the session itself is read-only on PostgreSQL and MySQL, and a
SQLite file is opened read-only. A BigQuery connection is read-only with
the box off too: see [BigQuery](#bigquery). A Redis or ClickHouse
connection's box cannot be turned off.

:::caution
An Amazon Aurora MySQL reader whose cluster does not forward writes keeps
the session read-write whatever it is told, and refuses every write
itself. There the SQL editor's Read-only runs and agents' reads go ahead
on the reader's word (`innodb_read_only`), and a run fails if a failover
makes the instance the writer while it runs.
:::

The box is ticked by default for production, and not for the other
environments. A Files connection's is ticked whatever its environment.
Turn it off to edit. A change applies from the next time
you connect. Where a new production connection's box starts is
**New production connections open read-only** in
[Settings](/settings-window/).

Production stays careful with the box off too:

- A save asks first, with its statements on screen.
- The SQL editor still runs read-only.
