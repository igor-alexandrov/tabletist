---
title: Tabletist, a database client for you and your agents
description: A native desktop app for humans and a CLI for coding agents, on the same saved connections. PostgreSQL, MySQL, MariaDB, SQLite, BigQuery, Redis, DuckDB and local files. Free and open source.
---

A native desktop app for humans. A powerful CLI for coding agents. One
place to manage database connections, permissions and access.

- [Download Tabletist](/download/) for macOS, Windows and Linux.
- [Explore the CLI](/cli/).
- [Star on GitHub](https://github.com/tabletist/tabletist).

## Performance

On our Linux x86-64 machine, Tabletist v2026.12.3 opened its first window in
93.7 ms with a warm cache and used 126.8 MiB at idle. A 10,000-row PostgreSQL
query showed its first row in 12.9 ms. See the [benchmarks and method](/benchmarks/)
and [compare database clients](/compare/).

## The app

Browse, filter and edit tables, review the SQL of every change before it
is saved, and read execution plans. See the [desktop app](/desktop/).

## The command line

`tabletist query`, `describe` and `search` read the connections you open to
programs, through Tabletist, in a read-only transaction and within
the limits you set. See the [command line](/command-line/).

## Agents

An agent never receives a database password. You choose its connections,
hide tables, mask columns, publish queries and approve each change it
proposes. See [agents](/agents/) and [proposed changes](/proposed-changes/).

## Files beside databases

Open CSV, TSV, Excel, JSON, NDJSON, Parquet and DuckDB files as tables and
[join them to a live PostgreSQL table](/join-csv-postgres/).
