---
title: Files and command line
description: Where Tabletist keeps its settings, state and logs on Linux, macOS and Windows, and its command-line options.
---

Tabletist keeps settings and state in two folders. Its command-line
options are at the end of this page.

| System | Settings | State |
| --- | --- | --- |
| Linux | `~/.config/tabletist` | `~/.local/state/tabletist` |
| macOS | `~/Library/Application Support/dev.tabletist.Tabletist` | The same folder |
| Windows | `%APPDATA%\tabletist\Tabletist\config` | `%LOCALAPPDATA%\tabletist\Tabletist\data` |

On Linux, `XDG_CONFIG_HOME` and `XDG_STATE_HOME` move the two folders.
An administrator's policy, `managed.toml`, is in a third place of its own:
[The administrator's policy](/administrator-policy/).

The [standalone command line](/standalone-command-line/) reads none of
these folders. Its places are fixed, and no variable moves them. On Linux:

| Place | Holds |
| --- | --- |
| `/etc/tabletist/standalone/profiles/<name>.toml` | The profiles an administrator provisions, root's |
| `/etc/tabletist/standalone/secrets/`, `/etc/tabletist/standalone/ca/` | The password and CA files a profile names, root's |
| `/var/lib/tabletist/standalone/audit/<profile>/<uid>/audit.sqlite3` | The audit log of each profile and user, the user's own, `0600` |

On macOS they are all in
`/Library/Application Support/Tabletist/Standalone`, and on Windows in
`C:\ProgramData\Tabletist\Standalone`, with a policy of its own there: see
[the places on each system](/standalone-command-line/#provision-a-profile).

| File | Folder | Holds |
| --- | --- | --- |
| `settings.toml` | Settings | The options in [The settings file](/settings-file/) |
| `connections.toml` | Settings | Your saved connections. It never holds a password |
| `known_hosts.json` | Settings | The SSH host keys you trusted |
| `queries.json` | Settings | Your [saved queries](/saved-queries/), by saved connection: each one's name, title, description, SQL and parameters. Never a value, a result, a password or a host. It approves nothing. Saved under `queries.json.lock`, so two Tabletists take turns, and a save over a version changed since is a conflict you answer |
| `descriptions.json` | Settings | Your descriptions of tables and columns, and your guidance, by saved connection. It shares nothing by itself |
| `themes/` | Settings | Palette files |
| `last_used.json` | State | When each saved connection last connected |
| `table_lists.json` | State | How each saved connection lists its tables, where you switched it in the sidebar |
| `connections.moved` | State | A note that your connections are kept in `connections.toml` |
| `session.json` | State | The connection windows open when Tabletist last quit, each with the database it was on, its table tabs and its row panel, and each saved connection's window as it last had it: its table tabs, with their sort and filters, and whether the row panel was shown. Written at quit, when a connection's window closes or gets another connection, when a database switch drops its tables, and when a connection is deleted. Not written while `connections.toml` cannot be read. A connection deleted from `connections.toml` by hand is taken out of it at the next write |
| `scripts.json` | State | The SQL editors, with their scripts: for each window open, and each window closed since its connection was last opened, its connection and database, each editor's number, text, mode and place among the tabs, and the tab in front. Only your account can read it. Written two seconds after a change at most, at quit, and when a connection is deleted, whose scripts go with it. Deleted when there is none to keep, and when `startup.restore_tabs` is off. A script over 1 MB is left out. Not written while `connections.toml` cannot be read |
| `recents.json` | State | What you opened last on each saved connection, by its id: up to eight tables and views, with the database each is in and when it was opened, for the start screen. Written when something opens, when Clear is pressed, when an object the database no longer lists is dropped, and when a connection is deleted |
| `labels.json` | State | The column you chose to label each table's rows in a foreign key's list, by saved connection and, on PostgreSQL, by database |
| `export_options.json` | State | The options last chosen for each format of an export and of Copy as, by format, written when an export starts: CSV, TSV, JSON, JSON Lines, SQL INSERT and Markdown. An option this version does not know is kept and written back |
| `assistant_readings.json` | State | The readings you picked when the assistant asked which one a request meant, for each saved connection, at most 50 each. Deleting a connection drops its readings. A value this version cannot read is kept and written back |
| `keys.default.toml` | State | Every key in force, commented, as `:keys default` writes it for you to copy lines from. Written again each time, and never read |
| `tabletist.log`, `tabletist.previous.log`, `panic.log` | State | Logs. `tabletist.log` is the latest start's, and `tabletist.previous.log` the start's before it, which goes on writing there while that copy is still open. `panic.log` has one line for each crash |
| `duckdb-extensions/` | State | The readers DuckDB installs for Files connections the first time one needs them: Excel's |
| `agents.sqlite3` | State | Every call made from the command line or by agents: the tool, the statement and its values, and how it ended. Never a row |
| `history.sqlite3` | State | The query history, by saved connection: each statement run from the SQL editor, a grid's save (its whole transaction, with the values you typed written in), a filter or sort you set, and the `SELECT` an export ran, with when, how long, its rows and how it ended, and a filter's table, filter and sort. An agent's run is kept as its call's place in `agents.sqlite3`, its tool, rows, time and result, never what it sent, its name included: the History tab reads that from `agents.sqlite3`. Never a result's rows. Kept to `editor.history.keep` per connection, and written on its own: a statement never waits for it |
| `approvals.json` | State | What you approved for programs and Ask: programmatic access's switch, each connection's level with its target, hidden tables, masked columns and limits, each publication with its SQL, each description shared, and Ask's switch for each connection. Checked against an entry in the system keyring before anything is served; see [the approval record](/agents/#the-approval-record). Written under `approvals.lock` |
| `approvals_denied.json` | State | What the background service found taken away in your files and could not write into `approvals.json` yet, because the keyring did not take it. It only takes away, and is deleted once the record holds it |
| `agents_shown.json` | State | What agents may do, written from the approval record for an older Tabletist to read. This version decides nothing by it |
| `updates.json` | State | What the checks for updates found: when the last one that worked ran, the newest version seen, that release's page and notes while it is newer than this version, and when the Omarchy status line last told of it |
| `release-notes-<version>.md` | State | A release's notes, written for `$PAGER` when `n` shows them in the Omarchy look |
| `relaunch.json` | State | Each window's SQL editors (their number, text, mode and place among the tabs) and the tab in front, written as Restart now hands an update to its installer, and again as Tabletist quits for it, for the new version to reopen. That version deletes it once read, and so does Tabletist where the installer does not start or gives up |
| `mcp.sock`, `mcp.key`, `mcp.lock` | Runtime, else State | Where the [command line](/command-line/) and `tabletist mcp` reach the app, the key each proves it holds before either says more, and the lock the app holds while it listens. The socket and the key are there while programmatic access is on. The names are from before the command line, and stay |
| `service.sock`, `service.key` | Runtime, else State | Where `tabletist service` reaches the [background service](/command-line/#the-background-service) to ask how it is or to stop it, and the key each proves it holds. There while the service runs. The service holds `mcp.lock` too: a window and the service never serve at once |
| `service.pipe` | State | On Windows, in that socket's place: the name of the service's pipe, new at each start |
| `startup.lock` | State | Held while Tabletist changes [start at login](/command-line/#start-at-login), so that two do not at once |
| `startup/dev.tabletist.Tabletist.service.plist` | State | On macOS, the entry for start at login while it is turned off |
| `mcp.pipe` | State | On Windows, in the socket's place: the name of the pipe the command line and `tabletist mcp` reach the app by, new each time programmatic access is turned on |

The runtime folder is `/run/user/<your user id>/tabletist` on Linux, where
the system makes `/run/user` for you, and `~/.local/state/tabletist` where
it does not, whatever `XDG_STATE_HOME` says: an agent may run
`tabletist` without your variables. macOS has none, and uses the state
folder, or `.tabletist` in your home folder when the state folder's path is
too long for a socket. Windows has none either, and uses the state folder:
the app listens on a named pipe, whose name is new each time programmatic
access is turned on, and writes the name there for `tabletist` to find.

[Start at login](/command-line/#start-at-login) is an entry of your system's,
outside these folders. It is there only once you set it up:

- Linux: `dev.tabletist.Tabletist.service` in `~/.config/systemd/user`, and,
  turned on, a link to it in `default.target.wants` there.
- macOS: `dev.tabletist.Tabletist.service.plist` in `~/Library/LaunchAgents`,
  while it is turned on.
- Windows: a task in Task Scheduler, and no file of Tabletist's.

Passwords are kept in the system keyring, never in these files.
[Read about passwords](/connections/#passwords).

## Command-line options

| Option | Does |
| --- | --- |
| `--demo` | Runs with sample data in a throwaway profile |
| `--verbose` | Logs at debug level |
| `--version` | Prints the version |
| `--help` | Lists the options |
| `mcp` | Connects an agent to the running Tabletist, over its stdin and stdout. An agent starts it. When Tabletist is not running, or agents are off in it, it says so to the agent and ends |
| `connections`, `capabilities`, `schemas`, `tables`, `describe`, `query` | Read the connections you open to agents, through the running Tabletist, with an agent's rights: see [Command line](/command-line/) |
| `completions` | Writes a completion script for bash, zsh, fish or PowerShell |
| `--standalone --profile <name>` | Runs a read command from a provisioned profile, without the app: see [Standalone command line](/standalone-command-line/). Without `--standalone`, a command always asks the running app |

`--help` also lists `--demo-shot`, which saves a picture of the demo's
window to a file, and `--demo-size`, which sets that window's size. The
picture does not take the desktop's theme or font, only the system's light
or dark.
