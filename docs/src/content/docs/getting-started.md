---
title: Getting started
description: Look around with the sample database, then save a connection to your own.
---

Try Tabletist on its sample database, save a connection to your own, and
learn the few keys that get you around.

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
**No connections yet**. Press :key[Mod+N]{omarchy="`n`"} for a new
connection. Connections you keep in `.pgpass`, `pg_service.conf`, pgAdmin
or DBeaver can be imported instead, with **Import connections**: see
[Import connections](/tabletist/connections/#import-connections).

<a class="shot" href="/tabletist/assets/images/macos-connections.webp"><img src="/tabletist/assets/images/macos-connections.webp" alt="The connection picker with five saved connections, each tagged with its environment and when it was last used" width="2560" height="1600" loading="lazy"></a>

1. Give it a **Name** and pick its **Type**: SQLite, PostgreSQL, MySQL,
   BigQuery, Files (a folder of data files, see
   [Files](/tabletist/connections/#files)) or Redis.
2. For SQLite, choose the file. For a server, fill in **Host**, **Port**,
   **Database** and **User**. For BigQuery, fill in the **Project** and
   the service-account **Key file**, or leave the key empty to use Google
   Cloud's default credentials. For Redis, fill in **Host**, **Port** and
   the **Database**; see [Redis](/tabletist/connections/#redis).
3. Pick an **Environment**. It sets the connection's color, and production
   opens read-only unless you turn that off.
4. Press **Test** to check it, then **Save & Connect**.

<a class="shot" href="/tabletist/assets/images/macos-connection-edit.webp"><img src="/tabletist/assets/images/macos-connection-edit.webp" alt="The connection dialog for a production database behind an SSH tunnel, after a test that passed" width="2880" height="1800" loading="lazy"></a>

If you have a connection URL, paste it in the **URL** tab instead and press
**Fill**:look[ (in the Omarchy look, press `u` for **Paste URL**)]{omarchy all}. For example:

```text
postgres://app@db.example.com:5432/shop?sslmode=verify-full
```

TLS, SSH tunnels and where passwords are kept are covered in
[Connections](/tabletist/connections/).

## Find your way around

- **The header** holds a chip for each open connection. Click one to
  switch, or press :key[Mod+1 to 9]{omarchy="Ctrl+Shift+1 to 9"}. The chip of the connection you are in lists the server's other
  databases: pick one to switch to it, or :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux omarchy} it to open it in
  a new window beside this one.
- **The sidebar** lists the tables and views of one schema.
  :key[Mod+B]{omarchy="Ctrl+B"} shows or hides it.
- **Quick open** (:key[Mod+P]{omarchy="Ctrl+P"}) finds any table or view by name, from
  anywhere in the window.
- **Tabs** hold the tables and SQL editors you have open.
- **The row panel** on the right shows every field of the selected row.
  :key[Mod+Shift+R]{omarchy="Ctrl+Shift+R"} shows or hides it.

Press `?` for a list of the keys, when no text field has the keyboard and
no dialog is open. They are described in
[Keyboard shortcuts](/tabletist/keyboard-shortcuts/).

## Next

- [Browse a table](/tabletist/browsing-data/)
- [Edit its values](/tabletist/editing-data/)
- [Run SQL](/tabletist/sql-editor/)
