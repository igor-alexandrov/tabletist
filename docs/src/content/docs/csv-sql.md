---
title: Query CSV files with SQL
description: Count returns by reason in a sample CSV using DuckDB SQL in Tabletist. Set headers, delimiters and column types without importing rows into a database.
---

A CSV file becomes a table when you open it in Tabletist. DuckDB runs
your SQL locally, so you can group rows, check totals and export just
the result without creating a database.

## Count returns by reason

[Download Tabletist](/tabletist/download/) and save
[returns.csv](/tabletist/examples/returns.csv), or copy these lines to
a file named `returns.csv`.

```csv
order_id,reason
101,damaged
103,wrong title
104,damaged
```

1. [Add a connection](/tabletist/getting-started/#add-a-connection) named
   **Returns**. Choose **Files** for both type and source and add just
   `returns.csv`.
2. Under **Reading CSV**, set **Header row** to **Yes**. Choose **Test**,
   then **Save & Connect**. Open `returns` to check the two columns.
3. Press :key[Mod+T]{omarchy="Ctrl+T"} to open a SQL editor. Paste this
   query and press :key[Mod+Enter]{omarchy="Ctrl+Enter"}.

```sql
SELECT reason, count(*) AS return_count
FROM returns
GROUP BY reason
ORDER BY return_count DESC, reason;
```

| reason | return_count |
| --- | --- |
| damaged | 2 |
| wrong title | 1 |

[Export the SQL result](/tabletist/browsing-data/#exporting-a-sql-result)
for a two-row summary. The original file still has all three returns.

## When the grid looks wrong

| Symptom | What to change under Reading CSV |
| --- | --- |
| Each line appears in one column | Pick the actual delimiter, such as a semicolon. |
| An ID like `00104` lost its zeros | Set **Column types** to read everything as text. Cast numeric columns in SQL before adding them up. |
| A value far down the file fails to load | Infer types from all rows. The default sample covers the first 20,000. |

Close the connection and open it again after changing these settings.
**Reconnect** keeps the old choices. See [Files](/tabletist/connections/#files)
for per-file overrides.

To change a value, use the [editable grid](/tabletist/editing-files/).
SQL on files is read-only. To find returns missing from the order
database, [join this CSV to PostgreSQL](/tabletist/join-csv-postgres/).
