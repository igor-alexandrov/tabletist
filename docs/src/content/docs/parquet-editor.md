---
title: Parquet editor for inspecting and correcting rows
description: Try a three-row Parquet file in Tabletist. Check its column types, fix a quantity in the grid and verify the saved file with DuckDB SQL.
sidebar:
  label: Parquet editor
---

Use Tabletist to inspect a Parquet file read-only or edit individual
cells, add rows and delete rows. DuckDB reads the file locally. You can
check a correction with SQL without converting the file to CSV.

[Download Tabletist](/tabletist/download/) and save a fresh copy of
[shipments.parquet](/tabletist/examples/shipments.parquet) in a writable
folder of its own.

## Check the file before editing

[Create a connection](/tabletist/getting-started/#add-a-connection) named
**Shipments**, choose **Files**, point **Folder** at the sample folder
and choose **Save & Connect**. Open `shipments` in the sidebar. **Structure**
shows the path, format, size and columns. Check the path if you have
several copies.

In a [new SQL editor](/tabletist/sql-editor/), run this check.

```sql
SELECT count(*) AS shipments,
       sum(copies) AS total_copies
FROM shipments;
```

There are three shipments but only three copies in total. In the grid,
sort by `copies` ascending. Order **103** has zero copies. Suppose the
packing slip confirms that one copy went out.

## Correct the quantity and verify the save

1. Close the connection, edit its settings, turn off **Open read-only**
   and open it again.
2. In the **table grid**, select the `copies` cell for order **103**.
   :look[Press Enter in a classic look or `i` in the Omarchy look.]{all}:look[Press :key[Enter].]{mac win linux}:look[Press `i`.]{omarchy}
   Replace `0` with `1` and finish editing the cell.
3. Check the pending change and choose **Save**. Close and reopen the
   connection, then rerun the query. You should see **3 shipments and
   4 copies**. The [DuckDB join](/tabletist/duckdb-gui/) now finds no
   zero-copy orders.

## What happens to the original file?

:::caution
Keep a backup of real data. Opening an editable table loads the whole
file into memory. Saving writes a replacement beside the original and
then replaces it. Allow room for both files and avoid concurrent writers.
:::

Tabletist keeps the Parquet compression. DuckDB writes every row again,
so even a one-cell change can change the file's bytes throughout.
For a large file you only need to inspect, leave **Open read-only** on.

If the size or modification time changed since the read, the save stops
with your edits pending. Check the other writer's changes before
reloading, since reloading drops pending edits. See
[how file saves work](/tabletist/editing-files/) for the checks and their limits.
