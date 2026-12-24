---
title: Native Linux database client
description: Try Tabletist on Linux with a disposable SQLite database. Run the AppImage on x86_64 or ARM64, switch interfaces and choose how to store passwords.
---

Tabletist is a native Rust desktop client for PostgreSQL, MySQL, MariaDB,
SQLite, BigQuery and Redis. It also opens [DuckDB databases and local
files](/tabletist/duckdb-gui/). On Linux you can try both interfaces
against sample data before connecting to a server.

## Run the AppImage with sample data

[Download the Linux AppImage](/tabletist/download/#linux) for your CPU.
Run `uname -m` if you're unsure whether to choose `x86_64` or `aarch64`.
Save it as `Tabletist.AppImage`, open a terminal in that folder and run

```sh
chmod +x Tabletist.AppImage
./Tabletist.AppImage --demo
```

Without FUSE, use `./Tabletist.AppImage --appimage-extract-and-run --demo`.
The demo opens a disposable SQLite database. Open a SQL editor and run

```sql
SELECT name FROM users
WHERE active = 0;
```

You should get **Bob**. Quit to remove the demo profile. Run the same
AppImage without `--demo` to [save your own connection](/tabletist/getting-started/#add-a-connection).

## Choose your Linux interface

Linux starts in the keyboard-first Omarchy look on every desktop.
In **Settings › Appearance › Interface**, switch to the classic look
for rounded controls and conventional shortcuts. Try the switch in the
demo first, then set your preference in your regular profile.

<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Bookshop table in the keyboard-first Omarchy look on Linux" width="2560" height="1600" loading="lazy"></a>

<a class="shot" href="/tabletist/assets/images/linux-table.webp"><img src="/tabletist/assets/images/linux-table.webp" alt="The same Bookshop table in the classic Linux look" width="2560" height="1600" loading="lazy"></a>

## Set up your desktop

- The AppImage adds no launcher entry. For one, [install the release
  archive](/tabletist/download/#install-it-the-release-archive).
  Fedora users can also [install with DNF](/tabletist/download/#fedora).
- **Keyring** uses the desktop's Secret Service, such as GNOME Keyring
  or KWallet. Leave it unchecked to enter the password when connecting.
  See [Tabletist on Linux](/tabletist/your-look/#tabletist-on-linux)
  for SSH agents and file locations.
