<p align="center">
  <a href="https://tabletist.com/"><img src="assets/icon/tabletist-256.png" width="88" height="88" alt=""></a>
</p>

<h1 align="center">Tabletist</h1>

<p align="center">
  A fast, open-source database client for Linux, macOS and Windows.<br>
  Built in Rust with egui. Released under the MIT license.
</p>

<p align="center">
  <strong><a href="https://tabletist.com/download/">Download Tabletist</a></strong> ·
  <a href="https://tabletist.com/getting-started/">Getting started</a> ·
  <a href="#performance">Benchmarks</a> ·
  <a href="https://github.com/tabletist/tabletist/releases">Releases</a> ·
  <a href="https://github.com/tabletist/tabletist/discussions">Discussions</a>
</p>

Join a spreadsheet with a live PostgreSQL table, find the slowest step in a
query, or edit a row and review the SQL before you save.

![Tabletist on macOS. Filter books, edit a price, preview the UPDATE, then compare your edit with a change someone else saved.](assets/screenshots/macos-core-loop.webp)

## Install

| Platform | Get Tabletist |
| --- | --- |
| macOS | `brew install --cask tabletist` or [download the universal DMG](https://tabletist.com/download/#macos) |
| Windows | [Download the x64 or ARM64 installer](https://tabletist.com/download/#windows). No administrator rights required. |
| Linux | [Download the AppImage or tarball](https://tabletist.com/download/) for x86_64 or aarch64. Both require glibc 2.39 or newer. |
| Fedora 43+ | `sudo dnf copr enable aleksandrov/tabletist` then `sudo dnf install tabletist` |

**Try it without a database.** Run `tabletist --demo` from a terminal.
For the Linux AppImage, [make it executable](https://tabletist.com/download/#try-it-the-appimage)
and run `./tabletist-<version>-x86_64.AppImage --demo` from its folder,
substituting the version and architecture you downloaded.

Open the `big` table to sort and filter 100,000 rows. The demo uses a
temporary SQLite database and leaves your saved connections alone.

## Why Tabletist?

- **Query files alongside live data.** Open a folder of CSV, Parquet, JSON
  or Excel files as tables. [Attach a saved connection](https://tabletist.com/connections/#files)
  read-only to join a spreadsheet with PostgreSQL, MySQL or SQLite using DuckDB.
- **See exactly what a save will change.** Production connections open
  read-only by default. When you enable edits, [Review SQL](https://tabletist.com/editing-data/)
  shows the statements before they run. If someone else changed a row, the
  save stops and shows the original, current and proposed values side by side.
- **Find slow queries.** Run `EXPLAIN ANALYZE` on a PostgreSQL query to see
  a [plan tree](https://tabletist.com/sql-editor/#plans) that highlights
  the slowest operation and flags large errors in row estimates.
- **Stay on the keyboard.** Jump to a table with quick open, follow foreign
  keys and write SQL with completion and optional Vim bindings. On
  [Omarchy](https://tabletist.com/your-look/#the-omarchy-look),
  Tabletist follows your desktop theme as you switch it.
- **Give scripts and coding agents read-only access.** Choose which
  connections to share, set limits and inspect the
  [log of calls](https://tabletist.com/agents/). Agents and scripts
  read them with the command line: `tabletist search Bookshop customer`,
  `tabletist describe Bookshop orders`,
  `tabletist query Bookshop --stdin --format json`,
  through the running app and with its read-only limits. To serve them
  with every window closed, start the
  [background service](https://tabletist.com/command-line/#the-background-service)
  yourself. See the
  [command line](https://tabletist.com/command-line/), and the
  [skill](skills/tabletist/SKILL.md) for Claude Code and Codex. The MCP
  server, `tabletist mcp`, is deprecated and keeps working: see the
  [migration guide](https://tabletist.com/mcp-migration/).
- **Publish the reports agents may run.** Save a query with typed
  parameters, preview what programs would get, and publish that exact
  revision. Scripts and agents run it by name with
  `tabletist run "Bookshop · dev" monthly_revenue --param month=2026-12-01`,
  and never see its SQL. A connection can allow its
  [published queries](https://tabletist.com/saved-queries/) and
  nothing else. Tabletist keeps what you approved checked against the
  system keyring, so a program that edits its files but cannot reach
  that keyring gets nothing more. A program running with all your rights
  can; [what it protects against](https://tabletist.com/agents/#what-it-protects-against)
  says where the line is.

If Tabletist makes your work easier, **star it on GitHub** to help other
developers find it.

## Supported databases and files

| Source | What you can do |
| --- | --- |
| PostgreSQL, MySQL, MariaDB, SQLite | Browse tables, run SQL and edit rows |
| BigQuery | Browse, filter and run read-only queries |
| Redis | Browse keys by prefix and inspect values on a standalone server, read-only. Let scripts and agents read the prefixes you choose |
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

See [AGENTS.md](AGENTS.md) for the architecture, test suites and release
process. To report a bug or suggest a feature, [open an issue](https://github.com/tabletist/tabletist/issues).

## License

Tabletist is [MIT licensed](LICENSE). Bundled fonts and icons retain their
[own licenses](THIRD_PARTY_NOTICES.md).
