<p align="center">
  <a href="https://tabletist.com/"><img src="assets/icon/tabletist-256.png" width="88" height="88" alt=""></a>
</p>

<h1 align="center">Tabletist</h1>

<p align="center">
  <strong>A database client for you and your agents.</strong><br>
  A native desktop app for you. A CLI for your coding agents.<br>
  Shared database connections, permissions you control and changes you approve.
</p>

<p align="center">
  <strong><a href="https://tabletist.com/download/">Download Tabletist</a></strong> ·
  <a href="https://tabletist.com/getting-started/">Getting started</a> ·
  <a href="#command-line">CLI</a> ·
  <a href="#performance">Benchmarks</a> ·
  <a href="https://github.com/tabletist/tabletist/releases">Releases</a> ·
  <a href="https://github.com/tabletist/tabletist/discussions">Discussions</a>
</p>

Tabletist is free and open source for macOS, Windows and Linux. It's built
in Rust with egui and runs on your computer. No account, no sync and no
server of ours in the middle.

![Tabletist on macOS. Filter books, edit a price, preview the UPDATE, then compare your edit with a change someone else saved.](assets/screenshots/macos-core-loop.webp)

## Install

| Platform | Get Tabletist |
| --- | --- |
| macOS | `brew install --cask tabletist` or [download the universal DMG](https://tabletist.com/download/#macos) |
| Windows | [Download the x64 or ARM64 installer](https://tabletist.com/download/#windows). No administrator rights required. |
| Linux | [Download the AppImage or tarball](https://tabletist.com/download/) for x86_64 or aarch64. Both require glibc 2.39 or newer. |
| Fedora 43+ | `sudo dnf copr enable aleksandrov/tabletist` then `sudo dnf install tabletist` |
| macOS or Linux (from source) | `brew install tabletist/tap/tabletist` |

**Try it without a database.** Run `tabletist --demo` from a terminal.
For the Linux AppImage, [make it executable](https://tabletist.com/download/#try-it-the-appimage)
and run `./tabletist-<version>-x86_64.AppImage --demo` from its folder,
substituting the version and architecture you downloaded.

Open the `big` table to sort and filter 100,000 rows. The demo uses a
temporary SQLite database and leaves your saved connections alone.

## Desktop app

- **Find the row.** Type a few letters in quick open to find a table.
  Filter by a cell's value, follow a foreign key or open the row panel
  to read long text and explore JSON. On
  [Omarchy](https://tabletist.com/your-look/#the-omarchy-look),
  Tabletist follows your desktop theme as you switch it.
- **Know what a save will do.** Grid edits stay pending until you save.
  [Review the SQL](https://tabletist.com/editing-data/) first. If someone
  else changed a row, the whole save stops and you see the original,
  current and proposed values side by side. Production opens read-only.
- **Join a spreadsheet to a live table.** Open a folder of files as tables.
  [Attach a saved connection](https://tabletist.com/connections/#files)
  to PostgreSQL, MySQL or SQLite read-only. DuckDB runs the join inside
  Tabletist without importing the files first.
- **See where the time went.** The SQL editor completes table names,
  columns and aliases and offers optional Vim keys. Run `EXPLAIN ANALYZE`
  on PostgreSQL to see the slowest step and large errors in row estimates
  in the [plan tree](https://tabletist.com/sql-editor/#plans).

## Command line

The app and the `tabletist` command are one program. Your agent asks
Tabletist to open a saved connection, so it doesn't need the database
password. [Programmatic access](https://tabletist.com/agents/) is off by
default. You choose which tables an agent can see and which values it can
read. The same limits apply when you run the command yourself.

For example, with read access to `Bookshop · dev`, find a table, inspect
its columns and read five rows.

```sh
tabletist connections
tabletist search 'Bookshop · dev' customer
tabletist describe 'Bookshop · dev' orders
tabletist query 'Bookshop · dev' 'SELECT id, total FROM orders ORDER BY id LIMIT 5'
```

- **Publish a report.** Save a query with typed parameters and
  [publish the revision you reviewed](https://tabletist.com/saved-queries/).
  Scripts and agents can run it by name without seeing the SQL. You can
  limit a connection to published queries alone.
- **Review a proposed change.** On local, development and staging
  connections, you can let agents [propose changes](https://tabletist.com/proposed-changes/)
  to specific tables. You see the rows before and after. Only you can
  approve the change in the app.
- **Check what ran.** The [log of calls](https://tabletist.com/agents/#the-log)
  records the statement, how it ended and how long it took. It leaves
  out the returned rows. See [what the permissions protect against](https://tabletist.com/agents/#what-it-protects-against).

Keep the app open or start the [background service](https://tabletist.com/command-line/#the-background-service)
to serve the same connections with every window closed. On a server or CI
runner, [`tabletist-cli`](packaging/cli/README-CLI.md) runs read-only
commands with an administrator's profile and needs no app.

[CLI reference](https://tabletist.com/command-line/) ·
[Skill for Claude Code and Codex](skills/tabletist/SKILL.md) ·
[Migration from the deprecated MCP server](https://tabletist.com/mcp-migration/)

## Supported databases and files

| Source | What you can do |
| --- | --- |
| PostgreSQL, MySQL, MariaDB, SQLite | Browse tables, run SQL and edit rows |
| BigQuery | Browse, filter and run read-only queries |
| Redis | Browse keys by prefix and inspect values on a standalone server, read-only. Choose which prefixes agents can read. |
| ClickHouse | Browse, filter and run SQL that reads, in the desktop app only. On the main branch and not released yet: the releases so far only check the server. |
| DuckDB, CSV, TSV, Parquet, JSON, NDJSON, Excel | Query files together and [edit supported formats](https://tabletist.com/editing-files/). Excel is read-only. |

<details>
<summary>See the SQL editor on Omarchy and the conflict view on Windows</summary>

![SQL editor and query results in the keyboard-first Omarchy layout](assets/screenshots/omarchy-sql.webp)

![Windows showing the original row, the server's version and your pending edit](assets/screenshots/windows-edit-conflict.webp)

</details>

## Performance

We measured **Tabletist 0.11.1** on Linux x86_64 with Hyprland, an AMD
Ryzen AI MAX+ 395 and 128 GB of RAM. Startup runs from launching the
unpacked binary with an empty profile to seeing a stable connection picker.

| Measurement | Median |
| --- | ---: |
| Startup, warm cache (20 runs) | **90 ms** |
| Startup, cold cache (20 runs) | 115 ms |
| Memory at the first screen (PSS + GPU, 3 runs) | 129.1 MiB |
| Memory with 100,000 SQLite rows loaded (PSS + GPU, 5 runs) | 157.8 MiB |

The AppImage took 156 ms warm and 176 ms cold.
[See the raw results, reproduce the tests and compare releases](contrib/measure/README.md#results-2026-12-19).

## Build from source

Install [rustup](https://rustup.rs/) and the
[build dependencies](https://tabletist.com/build-from-source/).
Run these commands from the repository root.

```sh
cargo build --release --locked
./target/release/tabletist --demo
```

To build the standalone CLI, run `cargo build --release --locked -p tabletist-cli`.

See [AGENTS.md](AGENTS.md) for the architecture, test suites and release
process. To report a bug or suggest a feature, [open an issue](https://github.com/tabletist/tabletist/issues).

## Sponsor

[Neon](https://neon.com/) sponsors Tabletist. See [Connect to Neon](https://tabletist.com/neon/) for direct (recommended) and pooled connection setup.

## License

Tabletist is [MIT licensed](LICENSE). Bundled fonts and icons retain their
[own licenses](THIRD_PARTY_NOTICES.md).
