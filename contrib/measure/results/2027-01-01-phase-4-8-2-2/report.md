# Standalone DuckDB discovery: findings only

**No production change.** Most of what a DuckDB command costs is opening
DuckDB once. Within one command we found no check or catalog read done twice.
One step does wasted work, and no way around it that we tried is both safe and
large enough. Nothing here measures a candidate: the paired run is the same
parent build against itself.

[Method and commands](method.md) · raw data: [A/A](aa.json.gz),
[diagnosis](diagnosis.json.gz), [catalog](catalog.json.gz)

## A/A: the parent against itself

Medians of 32 rounds a role, over eight blocks, none of them rejected. Roles A
and B use identical files. The 6.39 ms gap in small CLI discovery (+4.3%)
measures variability. The intervals give differences in milliseconds.

| Program and fixture | Workflow | A, wall ms | B, wall ms | B − A, 95% | CPU ms, A / B | Peak RSS MiB, A / B |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| tabletist-cli, SQLite | discovery | 23.3 | 23.5 | -0.9 to +1.0 | 20.3 / 20.3 | 18.9 / 18.8 |
| tabletist-cli, SQLite | investigation | 26.0 | 26.2 | -1.3 to +1.6 | 23.5 / 23.6 | 20.5 / 20.6 |
| tabletist-cli, DuckDB, 6 tables | discovery | 149.4 | 155.8 | -2.8 to +16.9 | 165.0 / 170.1 | 51.8 / 51.7 |
| tabletist-cli, DuckDB, 6 tables | investigation | 195.4 | 197.2 | -6.5 to +13.5 | 207.9 / 209.5 | 56.8 / 56.6 |
| tabletist-cli, DuckDB, 236 relations | discovery | 233.6 | 239.9 | -16.5 to +18.0 | 261.0 / 267.9 | 62.7 / 62.7 |
| tabletist-cli, DuckDB, 236 relations | investigation | 311.0 | 309.6 | -14.6 to +15.4 | 334.6 / 336.7 | 67.4 / 67.5 |
| tabletist --standalone, SQLite | discovery | 26.0 | 25.9 | -2.7 to +0.8 | 22.7 / 22.7 | 19.5 / 19.5 |
| tabletist --standalone, SQLite | investigation | 29.0 | 28.2 | -2.2 to +1.2 | 26.4 / 25.7 | 21.0 / 21.0 |
| tabletist --standalone, DuckDB, 6 tables | discovery | 156.2 | 155.8 | -10.6 to +5.8 | 175.6 / 169.2 | 53.2 / 53.2 |
| tabletist --standalone, DuckDB, 6 tables | investigation | 205.5 | 198.7 | -18.3 to +4.0 | 217.6 / 213.5 | 57.9 / 58.0 |
| tabletist --standalone, DuckDB, 236 relations | discovery | 241.3 | 236.8 | -13.2 to +3.6 | 263.9 / 258.9 | 63.8 / 64.0 |
| tabletist --standalone, DuckDB, 236 relations | investigation | 305.5 | 301.7 | -23.1 to +5.1 | 329.1 / 328.1 | 68.5 / 68.8 |

Of 420 comparisons, single steps and queries included, none was found to pass
the audit's threshold. 61 were inconclusive, and in 3 the interval left out
zero, though there is nothing to find. Discovery of the small DuckDB fixture by
`tabletist-cli` is one of the inconclusive: its medians lay 6.4 ms apart, so a
saving of 3 ms a discovery would be lost in this noise. All 222 answers of each
role met their contract, refusals included, and the two roles agreed.

## Command medians

Each cell gives A / B wall time in ms for 32 fresh launches per role.
The workflow clock also includes answer validation between launches.
The last four rows are separate reads. The raw data includes CPU and peak
RSS for each command.

| Command | CLI, 6 tables | CLI, 236 relations | Desktop standalone, 6 tables | Desktop standalone, 236 relations |
| --- | ---: | ---: | ---: | ---: |
| discovery, step 1: connections | 4.01 / 3.91 | 3.65 / 3.79 | 4.35 / 4.11 | 3.88 / 3.99 |
| discovery, step 2: capabilities | 3.43 / 3.45 | 3.47 / 3.46 | 4.02 / 3.68 | 3.60 / 3.68 |
| discovery, step 3: schemas | 34.81 / 36.07 | 55.74 / 57.33 | 36.06 / 36.18 | 56.58 / 55.86 |
| discovery, step 4: tables | 34.23 / 35.64 | 56.28 / 57.30 | 36.39 / 35.93 | 58.00 / 55.67 |
| discovery, step 5: describe | 34.60 / 35.37 | 55.96 / 57.91 | 35.68 / 35.48 | 57.26 / 56.48 |
| discovery, step 6: describe, 50 columns | 34.12 / 34.66 | 56.20 / 57.77 | 36.73 / 35.60 | 57.29 / 57.13 |
| investigation, step 1: search | 34.70 / 34.82 | 56.95 / 58.11 | 36.55 / 35.86 | 57.34 / 55.90 |
| investigation, step 2: describe | 34.39 / 35.96 | 57.29 / 58.26 | 36.90 / 35.88 | 57.56 / 56.16 |
| investigation, step 3: query: point lookup | 40.71 / 40.87 | 63.05 / 63.68 | 42.80 / 40.93 | 63.39 / 61.84 |
| investigation, step 4: query: join and group | 41.21 / 40.83 | 64.04 / 62.60 | 43.79 / 41.53 | 62.95 / 61.35 |
| investigation, step 5: query: page of 100 | 41.32 / 41.49 | 63.80 / 62.44 | 42.46 / 41.85 | 62.75 / 62.13 |
| query: SELECT 1 | 41.12 / 41.02 | 62.84 / 62.57 | 41.73 / 40.54 | 63.23 / 62.20 |
| query: point lookup | 40.83 / 41.89 | 63.48 / 62.96 | 41.87 / 41.15 | 62.34 / 62.93 |
| query: 100 rows | 42.32 / 41.22 | 63.40 / 62.38 | 42.52 / 41.52 | 63.77 / 61.74 |
| query: aggregate of 1,000,000 | 40.96 / 42.33 | 62.74 / 62.47 | 42.84 / 41.26 | 63.57 / 63.11 |

## Where a command's time goes

`tabletist-cli schemas`, instrumented, medians of 20 in ms. The steps are
medians of their own, grouped within each command, and do not add up
exactly.

| Step | 6 tables | 236 relations |
| --- | ---: | ---: |
| Whole command | 36.35 | 57.73 |
| Engine start | 12.48 | 12.06 |
| Settings and lock | 0.84 | 0.93 |
| Attach | 0.66 | 8.81 |
| Restriction check | 2.74 | 3.00 |
| Catalog: tables and views | 6.48 | 8.21 |
| Catalog: columns | 4.60 | 10.16 |
| Catalog: constraints | 0.57 | 1.36 |
| Session close | 2.72 | 5.99 |
| Before and after `main` | 2.35 | 5.18 |
| Arguments, profile, policy, access | 0.71 | 0.71 |
| Audit: open, write, prune | 0.44 | 0.45 |
| Snapshot trust and sidecars, before and after | 0.05 | 0.05 |
| The operation itself, and its answer | 0.04 | 0.14 |

`connections`, which opens no database, took 4.14 ms. Four of the six discovery processes open DuckDB. Each checks policy and
file trust and writes its own audit record. The trust, sidecar and audit work is too small to be a reason to touch
it. Each open reads the catalog once, in three statements over four functions.

## The wasted work

DuckDB makes its 47 built-in views the first time anything scans the tables or
views of its own schemas, and `duckdb_columns()` then binds each. Our filter
drops them afterwards. In one engine the columns statement took 5.86 ms, and
1.23 ms once the views were bound: the 4.6 ms difference includes any other warm-up effects, so it only
approximates the potential saving per open.

Estimates from fresh engines, medians in ms of the three catalog statements:

| Way | n | 6 tables | | 236 relations | |
| --- | ---: | ---: | ---: | ---: | ---: |
| Present | 40 | 13.52 | | 21.02 | |
| Without `duckdb_views()` | 40 | 12.82 | −0.70 | 20.34 | −0.68 |
| Columns first | 40 | 13.16 | −0.36 | 21.16 | +0.14 |
| `pragma_table_info`, one statement | 40 | 10.34 | −3.18 | 62.68 | +41.66 |
| `pragma_table_info`, each relation | 40 | 11.36 | −2.16 | 109.49 | +88.47 |
| *Repeat:* present | 18 | 14.67 | | 23.80 | |
| *Repeat:* without `duckdb_views()` | 18 | 14.06 | −0.61 | 22.98 | −0.82 |
| *Repeat:* `pragma_table_info`, one statement | 18 | 11.35 | −3.32 | 67.66 | +43.86 |

The repeat is the reviewer's, with the same probe and a driver of its own.

- **Without `duckdb_views()`** the making of the views moves into the next
  scan. Four opens would save under 3 ms of a discovery, about 2%. The probe
  also lists no views there, which the product would have to find among the
  columns.
- **`pragma_table_info`** binds no built-in view. It costs far more on a large
  catalog, fails where a snapshot holds a view whose table is gone (the
  present way serves the rest), and does not say which columns are generated.
  A search of each table's SQL for `GENERATED ALWAYS` missed none and also
  marked two plain tables.

The audit's threshold for a command is 10% and 0.5 ms. Neither way passes it
on both fixtures, and the second is not safe as it is.

## Seen beside it

A point lookup's operation took 5.41 ms, and its named steps about 1.1 ms of
that. The thread that watches a DuckDB statement sleeps 5 ms at a time, and the
statement's end waits for it, which fits the rest. We did not test a change.
It is no repeated work, does not touch discovery, and Files connections share
it, so it is left for a decision of its own.

## Limits

One Linux machine, warm files, two synthetic fixtures. The diagnostic program
is another build than the parent, so its times give shares and not the
product's. The catalog times are estimates: each cell is written as `Debug`
text inside the clock. The safety checks cover the four fixtures named in
`duckdb_catalog.py`, not every schema DuckDB can hold.
