---
title: A DBeaver alternative for everyday SQL work
description: Check which databases Tabletist supports, then try a SQLite join and export the result. See when to keep DBeaver for other database engines.
sidebar:
  label: DBeaver alternative
---

If your usual DBeaver session involves checking a schema, running a
join and sending someone a CSV, you can try that whole sequence in
Tabletist with a local sample database.

## Does Tabletist cover your databases?

[DBeaver Community](https://dbeaver.io/) lists PostgreSQL, MySQL,
SQL Server and Oracle among the databases it supports. Tabletist has
built-in connection types for PostgreSQL, MySQL (including MariaDB),
SQLite, BigQuery, Redis and [Files](/tabletist/connections/#files).
You can't add a JDBC driver to extend that list.

Keep DBeaver for SQL Server or Oracle work. For a mixed workflow you
can try Tabletist on one supported database first. BigQuery and Redis
are read-only, and Redis has a key browser without a command console.

## From a schema to a CSV report

[Download Tabletist](/tabletist/download/) and open the
[sample database](/tabletist/getting-started/#look-around-first) from a terminal.
If you installed the macOS app in **Applications**, run

```sh
/Applications/Tabletist.app/Contents/MacOS/tabletist --demo
```

If `tabletist` is on your `PATH`, run `tabletist --demo`.

1. Open `orders` in the sidebar. In [Structure](/tabletist/browsing-data/#structure),
   find the foreign key from `user_id` to `users.id`.
2. Open a SQL editor with :key[Mod+T]{omarchy="Ctrl+T"}. Run this query
   with :key[Mod+Enter]{omarchy="Ctrl+Enter"}.

```sql
SELECT u.name, count(o.id) AS order_count
FROM users AS u
JOIN orders AS o
  ON o.user_id = u.id
GROUP BY u.id, u.name
HAVING count(o.id) > 1;
```

The result is one row, **Ada Lovelace** with **2** orders. Use
[Export on the SQL result](/tabletist/browsing-data/#exporting-a-sql-result)
and choose CSV. Open the saved file to check that it contains the
summary.

<a class="shot" href="/tabletist/assets/images/macos-sql.webp"><img src="/tabletist/assets/images/macos-sql.webp" alt="The Bookshop SQL editor with query results below the statement" width="2560" height="1600" loading="lazy"></a>

## When the CSV is your input

Tabletist can also [query a CSV directly](/tabletist/csv-sql/) or
[join it to PostgreSQL](/tabletist/join-csv-postgres/). These reads leave
the server schema alone. Bulk importing a file into a database table is
outside Tabletist's current [editing features](/tabletist/what-is-tabletist/#what-it-does-not-do-yet).
