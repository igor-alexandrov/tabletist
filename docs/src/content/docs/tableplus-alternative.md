---
title: A TablePlus alternative for reviewing database edits
description: Compare database coverage and try Tabletist's pending edits, SQL review and discard workflow in a disposable SQLite database on macOS, Windows or Linux.
sidebar:
  label: TablePlus alternative
---

If you use TablePlus to browse tables and correct individual rows,
try the same task in Tabletist. It's a free, MIT-licensed native desktop
client for macOS, Windows and Linux. You can inspect the SQL for a
pending change before deciding whether to save it.

## Check your connections first

[TablePlus lists](https://tableplus.com/) PostgreSQL, MySQL, MariaDB,
SQLite and Redis among its supported databases. Tabletist connects to
all five, though its Redis browser is read-only. Both also list BigQuery,
which Tabletist opens read-only.

If you rely on Microsoft SQL Server, Oracle or MongoDB, keep that in mind
before switching. TablePlus lists those engines and Tabletist has no
connection type for them. Check [Tabletist's current limits](/tabletist/what-is-tabletist/#what-it-does-not-do-yet)
against the work you do each day.

## Try a change without touching your database

[Download Tabletist](/tabletist/download/) and open the
[sample database](/tabletist/getting-started/#look-around-first) from a terminal.
If you installed the macOS app in **Applications**, run

```sh
/Applications/Tabletist.app/Contents/MacOS/tabletist --demo
```

If `tabletist` is on your `PATH`, run `tabletist --demo`.

1. In `users`, find the row with ID **2** and change the name from
   `Bob` to `Robert`. Finish editing the cell.
2. Choose **Review SQL** in the pending changes bar. Check the
   `UPDATE` and the condition that identifies the row.
3. Close the review and choose **Discard all**. The name returns to
   `Bob`. Repeat the edit and choose **Save** this time.

<a class="shot" href="/tabletist/assets/images/macos-edit-review.webp"><img src="/tabletist/assets/images/macos-edit-review.webp" alt="Review SQL showing a pending Bookshop edit before saving" width="2560" height="1600" loading="lazy"></a>

Open a [SQL editor](/tabletist/sql-editor/) on the demo connection and run

```sql
SELECT name FROM users WHERE id = 2;
```

The saved value is **Robert**. Quitting removes the demo database.

## Move one connection at a time

Start normally and [add a development connection](/tabletist/getting-started/#add-a-connection).
Check your SSH and TLS settings and try the same edit on test data.
A production connection starts read-only. If you enable grid writes,
a [production save](/tabletist/editing-data/#save) asks for confirmation
with the SQL on screen.
