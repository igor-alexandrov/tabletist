---
title: Getting Started
description: Look around with the sample database, then save a connection to your own.
nav_order: 3
---

## Look around first

You do not need a database to try Tabletist. Start it from a terminal with
`--demo`:

```sh
tabletist --demo
```

It opens a small SQLite database with a few tables, a view, and one table
of 100,000 rows for trying paging, sorting and cancel. The demo keeps its
settings and its database in a throwaway folder that is removed when you
quit, and it never touches your saved connections or your keyring. It
takes your desktop's theme and font as Tabletist always does: on Omarchy,
the theme of the moment. Where a package installed Tabletist on Omarchy,
the demo also sets up the theme template and hook the package ships, as a
first start does.

## Add a connection

Open Tabletist. With nothing saved yet, the picker says
**No connections yet**. Press Cmd/Ctrl+N for a new connection (`n` in the
Omarchy look).

{% include shot.html file="macos-connections" alt="The connection picker with five saved connections, each tagged with its environment and when it was last used" %}

1. Give it a **Name** and pick its **Type**: SQLite, PostgreSQL, MySQL,
   Oracle (read-only), BigQuery or Files (a folder of data files, see
   [Files]({% link _reference/connections.md %}#files)).
2. For SQLite, choose the file. For a server, fill in **Host**, **Port**,
   **Database** and **User** (for Oracle, the **Service name** in place of
   the database: see [Oracle]({% link _reference/connections.md %}#oracle)). For BigQuery, fill in the **Project** and
   the service-account **Key file**, or leave the key empty to use Google
   Cloud's default credentials.
3. Pick an **Environment**. It sets the connection's color, and production
   opens read-only unless you turn that off.
4. Press **Test** to check it, then **Save & Connect**.

{% include shot.html file="macos-connection-edit" alt="The connection dialog for a production database behind an SSH tunnel, after a test that passed" width="2880" height="1800" %}

If you have a connection URL, paste it in the **URL** tab instead and press
**Fill** (in the Omarchy look, press `u` for **Paste URL**). For example:

```text
postgres://app@db.example.com:5432/shop?sslmode=verify-full
```

TLS, SSH tunnels and where passwords are kept are covered in
[Connections]({% link _reference/connections.md %}).

## Find your way around

- **The header** holds a chip for each open connection. Click one to
  switch, or press Cmd/Ctrl+1 to 9 (Ctrl+Shift+1 to 9 in the Omarchy
  look). The chip of the connection you are in lists the server's other
  databases: pick one to switch to it, or Cmd/Ctrl-click it to open it in
  a new window beside this one.
- **The sidebar** lists the tables and views of one schema. On macOS and
  Windows the ones you opened recently are on top. Cmd/Ctrl+B shows or
  hides it.
- **Quick open** (Cmd/Ctrl+P) finds any table or view by name, from
  anywhere in the window.
- **Tabs** hold the tables and SQL editors you have open.
- **The row panel** on the right shows every field of the selected row.
  Cmd/Ctrl+Shift+R shows or hides it.

Press `?` for a list of the keys, when no text field has the keyboard and
no dialog is open. They are described in
[Keyboard Shortcuts]({% link _reference/keyboard-shortcuts.md %}).

## Next

- [Browse a table]({% link _guide/browsing-data.md %})
- [Edit its values]({% link _guide/editing-data.md %})
- [Run SQL]({% link _guide/sql-editor.md %})
