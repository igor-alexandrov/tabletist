---
title: What is Tabletist?
description: What Tabletist does, which databases and systems it works with, and what it does not do yet.
---

Why Tabletist exists, what it does, what it works with, and what it does
not do yet. To try it, go to [Download](/download/) or
[Getting started](/getting-started/).

## Why Tabletist

**A fast, native database client.** Tabletist connects to PostgreSQL, MySQL
(and MariaDB), SQLite, BigQuery, Redis and ClickHouse, and opens folders of CSV,
Parquet, JSON and Excel files as tables. It is written in Rust and draws its
own window, so there is no browser inside. It runs on Linux (Omarchy and
Hyprland first), macOS and Windows.

<a class="shot" href="/assets/images/macos-table.webp"><img src="/assets/images/macos-table.webp" alt="Tabletist with a table's data grid, the sidebar of tables on the left and the row panel on the right" width="2560" height="1600" loading="lazy"></a>

## What it does

- **Stays quick on a far-away server.** On PostgreSQL, MySQL and
  MariaDB, opening a table, loading a page, counting rows and running a
  read-only `SELECT` usually wait on the server once. On every database
  the window keeps answering while the database works.
  [Read about speed and security](/speed-and-security/).
- **Keeps your connections.** Saved connections sit in a picker, in groups
  you name, each tagged with its environment (local, dev, staging,
  production) and when it was last used. Open more than one and each is a
  chip in the window's header, and a second database of one connection
  opens in a window of its own.
- **Connects the way your servers need.** Direct connections, TLS
  (`verify-full` checks the certificate), and SSH tunnels with a password, a key file or
  your agent, through the `ProxyJump` and `ProxyCommand` hosts of your
  `~/.ssh/config`. Passwords live in the system keyring, are asked for
  when you connect, or come from a command or
  [1Password](/connections/#a-password-from-1password), and a MySQL password asked for in plain text goes
  only over TLS. BigQuery signs in
  with a service-account key file or Google Cloud's default credentials.
  [Read about connections](/connections/).
- **Browses tables.** A sidebar of one schema's tables and views, quick
  open to find any of them by name, a data grid with sorting, filters and
  paging done by the server, a row panel that shows every field of a row,
  and Structure and DDL views.
  [Browse a table](/browsing-data/).
- **Opens data files as tables.** A Files connection reads a folder, or a
  list, of CSV, TSV, Parquet, JSON, NDJSON, Excel and DuckDB files. It can
  attach your saved PostgreSQL, MySQL and SQLite connections, so one query
  joins a file to their live tables. When a value in a CSV does not fit
  its column, it names the row, the column and the value, and offers to
  read the column as text, read the value as empty, or skip the file. A
  file that fails another way can be skipped. Turn off **Open read-only**
  to edit the files.
  [Read about Files connections](/connections/#files).
- **Edits data safely.** Change values, and add, duplicate and delete
  rows. Dates have a calendar, and a foreign key of one column searches
  the table it points at as you type. Changes stay pending until you
  save. A save is
  one transaction. When someone else changed the same row, the save
  writes nothing and asks you what to do.
  [See how editing works](/editing-data/).
- **Runs SQL.** An editor per connection with completion, a formatter,
  Vim keys if you want them, a row limit and a timeout, read-only or
  read-write, and a History tab of what ran on the connection lately.
  [Open the SQL editor guide](/sql-editor/).
- **Copies and exports.** Select cells or rows in a table's grid or a
  SQL result, and copy them as CSV, TSV, JSON, Markdown or SQL INSERT.
  Export a table or a result to a file in those formats or JSON Lines.
  Exports run in the background, several at once if you like.
  [Copy and export](/browsing-data/#copying).
- **Lets scripts and agents read your databases.** Claude Code, Codex,
  Cursor and shell scripts ask Tabletist with its
  [command line](/command-line/). They read only the connections you
  allow, never get the connection's password, and are kept from what is
  in the tables you hide and the values of the columns you mask. You can
  read a log of their calls. Where you let them, they can propose a
  change, which is written only when you approve it in Tabletist.
  [Connect an agent](/agents/).
- **Is careful with production.** PostgreSQL, MySQL and SQLite keep
  read-only themselves, not a guess from the SQL. A production connection opens read-only unless
  you turn that off, and a save to production asks first, with the
  statements on screen.
- **Looks at home.** A macOS look in IBM Plex, and on Linux the Omarchy
  look: square, keyboard first, with vim keys. **Settings › Keyboard**
  changes the keys.
  [Your look](/your-look/) says how each look works on its
  system.
- **Speaks your language.** The app is in English, Português (Brasil) and
  Русский: **Settings › General › Language**, or your system's language.
  [Help translate it](/translating/).
- **Keeps itself up to date.** It checks GitHub for a new version. On
  macOS from Applications, and on Linux from the AppImage or the unpacked
  archive, it installs the new version when you restart, once the
  release's signature and the file's checksum check out; on Windows it
  links to the release.
  [See the download page](/download/).

## What it does not do yet

Tabletist is young. These are the limits you are most likely to meet:

- You can change values in existing rows, and add, duplicate and delete
  rows. Pasting rows is not built yet.
- Binary values, values over 256 KiB, views, and tables without a primary
  key or unique index cannot be edited.
- Importing a file into a table is not built yet.
- The SQL editor does not run read-write on a production connection.
- A BigQuery connection is read-only: BigQuery has no transactions to
  edit rows with. It has no DDL view, and agents cannot read it once it
  hides a table or masks a column.
- A Redis connection is read-only, to a standalone server: no Sentinel,
  Cluster or Unix socket, no editing of values or expiries, no command
  console, and no agents yet.
- A [ClickHouse connection](/connections/#clickhouse) is read-only, its SQL
  calls [functions from a list](/sql-editor/#sql-on-clickhouse), only loaded
  rows are exported, and no agent reads it yet.
- On a Files connection the SQL editor only reads: edit the files in the
  grid. Excel files open read-only, and only their first sheet.
- The Brazilian Portuguese translation has not had a native speaker's
  review yet.

## Compare desktop clients

The [TablePlus comparison](/tableplus-alternative/) walks through
reviewing a pending edit. The [DBeaver comparison](/dbeaver-alternative/)
takes a query from schema inspection to CSV export. Both use the sample
database and cover which engines each client supports.

## Open source

Tabletist is free and open source under the MIT license. The code, the
issues and the releases are on
[GitHub](https://github.com/tabletist/tabletist).
