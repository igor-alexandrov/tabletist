---
title: DuckDB GUI for local databases and files
description: Open a .duckdb database in Tabletist, browse its tables and join an order to a Parquet shipment with DuckDB SQL on Linux, macOS or Windows.
sidebar:
  label: DuckDB GUI
---

Tabletist runs DuckDB inside the desktop app. Open a `.duckdb` file to
browse its tables, then add a Parquet or CSV file to the same connection
to query them together. You can try this without installing a database
server or the DuckDB command line.

[Download Tabletist](/tabletist/download/) for Linux, macOS or Windows.

## Find the book that shipped with zero copies

1. Save [shop.duckdb](/tabletist/examples/shop.duckdb) and
   [shipments.parquet](/tabletist/examples/shipments.parquet) in an empty
   folder. Keep their names so the query below works.
2. [Add a connection](/tabletist/getting-started/#add-a-connection) named
   **Bookshop**. Choose **Files** as the type and **Folder** as the source.
   Pick that folder, leave **Open read-only** on and choose **Save & Connect**.
3. Expand `shop` in the sidebar and open `orders`. The database gives you
   a schema called `shop`, with its tables inside.
   The Parquet file appears as a single table called `shipments`.
4. Open a [SQL editor](/tabletist/sql-editor/) with :key[Mod+T]{omarchy="Ctrl+T"}
   and run this query with :key[Mod+Enter]{omarchy="Ctrl+Enter"}.

```sql
SELECT o.id, o.title, s.copies
FROM shop.orders AS o
JOIN shipments AS s
  ON s.order_id = o.id
WHERE s.copies = 0;
```

| id | title | copies |
| --- | --- | --- |
| 103 | Persuasion | 0 |

Remove the `WHERE` line to see all three orders. If you get a different
table name, check the sidebar. For example, when both `shipments.csv` and
`shipments.parquet` are present, use `shipments_parquet`.

## Decide where to make a correction

The title lives in DuckDB. The copy count lives in Parquet. Open the
source table in the grid to change either one after turning off **Open
read-only** and reopening the connection. The SQL editor on a
[Files connection](/tabletist/connections/#files) only reads, even when
the grid can save.

- **Wrong title?** A save changes the [DuckDB table in one transaction](/tabletist/editing-files/#edit-a-duckdb-file).
  Close other programs holding the database open before saving. Views
  are read-only.
- **Wrong count?** Follow the [Parquet editor example](/tabletist/parquet-editor/).
  Saving rewrites that file in full.

If you need to create tables or run migrations in a DuckDB database,
use a tool that accepts write statements. Tabletist also refuses SQL
that installs extensions or reads files outside the connection.
