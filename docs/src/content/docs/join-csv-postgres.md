---
title: Join a CSV file to PostgreSQL
description: Find returns missing from a PostgreSQL orders table. Attach a saved connection in Tabletist and run a read-only DuckDB join without uploading a CSV to a staging table.
---

A return arrived for an order you can't find. With Tabletist you can
compare a local CSV against a live PostgreSQL table in one query.
DuckDB runs the join in a **Files** connection and reads PostgreSQL
through a saved connection. The CSV needs no staging table.

[Download Tabletist](/tabletist/download/) and save
[returns.csv](/tabletist/examples/returns.csv). It contains order IDs
101, 103 and 104. You can also [make the file by hand](/tabletist/csv-sql/).

## Set up three sample orders

Use an empty, disposable PostgreSQL database. In a writable PostgreSQL
session, run this statement once. The table must be visible to a second
session, so commit it if your client requires that.

```sql
CREATE TABLE public.sample_orders (
  id integer PRIMARY KEY
);
```

Then insert the orders and commit the change.

```sql
INSERT INTO public.sample_orders (id)
VALUES (101), (102), (103);
```

[Save a PostgreSQL connection](/tabletist/getting-started/#add-a-connection)
with permission to read that table. For password authentication use the
keyring or a [password command](/tabletist/connections/#a-password-from-a-command).
A connection that prompts for a password each time cannot be attached.

## Find the unmatched return

1. Create a second connection of type **Files**. Set **Source** to
   **Files** and add `returns.csv`.
2. Expand **Join with saved connections**, select the PostgreSQL
   connection and change its attachment name to `store`. Choose **Test**.
   The first use downloads DuckDB's PostgreSQL reader.
3. Choose **Save & Connect**. Open the [SQL editor](/tabletist/sql-editor/)
   on the **Files** connection and run the following query.

```sql
SELECT r.order_id, r.reason
FROM returns AS r
LEFT JOIN store.sample_orders AS o
  ON o.id = r.order_id
WHERE o.id IS NULL;
```

The left join keeps every return. Only **104, damaged** has no matching
order, so only that row passes the filter. Remove the `WHERE` line and
add `o.id` to the select list to inspect the matches too.

## Adapt it to your database

The short name `store.sample_orders` looks in `public`. For another
schema, use all three parts, such as `store.sales.orders`. Check the
types of both IDs before joining, especially if leading zeros matter.

[Attached tables](/tabletist/connections/#files) stay read-only even if
you enable file editing. For a recurring import that must write orders
back to PostgreSQL, use a separate import process.
