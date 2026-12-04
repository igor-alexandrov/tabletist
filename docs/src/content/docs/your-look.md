---
title: Your look
description: The classic look and the Omarchy look, and how Tabletist works on macOS, on Windows and on Linux, from installing it to where its files are.
---

Tabletist has two looks. The classic look is the system's own: macOS's on
a Mac, Windows' on Windows, and on Linux macOS's with its keys written
with Ctrl, as Windows writes them. The Omarchy look is square and
keyboard first, with vim keys and the desktop's monospace font
throughout. Every Linux desktop starts in the Omarchy look, and macOS and
Windows in the classic one. **Settings › Appearance › Interface**
switches between the two at once, on every system; in the Omarchy look
it is the `interface` row, first in `appearance`.

The look switch in the header picks which part of this page shows, and
the keys every page writes: macOS, Windows, Linux (Classic) or Linux
(Omarchy).:look[ Here the four parts follow one another.]{all}

::::look{mac all}

## The macOS look

On a Mac, Tabletist has the macOS look: rounded controls, IBM Plex Sans
for the interface and IBM Plex Mono for data.

<a class="shot" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="Tabletist in its macOS look, with two connections in the bar at the top" width="2560" height="1600" loading="lazy"></a>

### Install on macOS

Tabletist needs macOS 11 or later. One download runs on both Apple
Silicon and Intel. Install it with `brew install --cask tabletist`, or
from the disk image as the
[Download page](/tabletist/download/#macos) shows.

### The window on macOS

- **The title bar holds your connections.** There is no separate title:
  the chips of the open connections sit beside the window's buttons, as
  tabs do in Safari. In full screen the window's buttons are hidden and
  the bar takes the whole width.
- **A window with no tab open shows the start screen.** One line says
  which database you are on, which server serves it and how many tables
  and views it lists (a production connection gets its red strip there,
  with Read-only where it is). Under it, the five tables, views and SQL
  editors you opened last on this connection, newest first; Clear empties
  the list. On your first visit the screen lists the largest tables
  instead, from the database's own statistics, so nothing is queried (a
  SQLite file lists its tables by name). Then
  three buttons: New SQL query, Switch database and Edit connection.
  Closing the last tab brings the screen back.
- **A search field sits under the connection line.** Start typing
  anywhere on the screen and what you type goes into it; the recents give
  way to the tables and views that match, grouped, with the first picked
  and the matched letters marked. It is the same search as Quick open
  (:key[Mod+P]), which opens it from anywhere. :key[Up] and :key[Down] move the pick, :key[Enter]
  opens it, :key[Alt+Enter] opens it in a new SQL editor reading its first
  rows, and :key[Esc] clears the search and brings the recents back.
- **Light and dark follow the system.** Tabletist changes with the
  Appearance setting while it runs. **Settings › Appearance** can keep it
  light or dark whatever the system says.
- **The menu bar holds the commands.** **File**, **Edit**, **View**,
  **Query**, **Window** and **Help** list the commands quick open runs,
  each with its key; **Tabletist → About Tabletist** shows the version, a
  link to the source code and the licenses of the fonts it bundles, and
  **Tabletist → Settings…** opens Settings. **Tabletist → Check for
  Updates…** opens Settings › Updates and asks GitHub for a newer
  version. **Download and install** there downloads and checks it; once
  it is ready, the start screen says so too, and **Restart now** installs
  it, or, with work open, **Restart when done** does once that work is
  done. **View → History** shows the
  window's [History tab](/tabletist/sql-editor/#history), and
  **View → Quick Open** opens quick open. A menu greys the commands that
  do not apply now, while it is open. Its keys do what they do where you
  are: :key[Mod+N] in the grid still adds a row, and the menu's **New
  Connection** is a click away. Settings, New Connection, Connections,
  Keyboard Shortcuts and View's Larger, Smaller and Actual Size work from the connection picker
  too. Previous Tab and Next Tab show no key in the menu, and their keys
  work all the same.
- **The sidebar's SQL Editor button has a clock.** Its main part opens a
  new SQL editor; the clock at its right shows the History tab, and looks
  pressed while that tab is in front.
- **The window has a scale, and the data a size of its own.**
  **Settings › Appearance › Interface scale** draws everything in the
  window larger or smaller, from 90% to 250%, on top of the Mac's own
  display scale: text, controls, rows and spacing together, so the
  layout keeps its shape. :key[Mod+=] and :key[Mod+-] step through the scales
  wherever you are (also **View → Larger** and **View → Smaller**), a
  toast says the one you reached, and :key[Mod+0] (**View → Actual Size**)
  puts back 100%. The data, grid cells, the SQL editor and JSON, has its
  size apart, from 11 to 16 points, which the scale multiplies, in IBM
  Plex Mono or JetBrains Mono, which Tabletist bundles, or in a monospace
  font installed on the Mac (Menlo, or one of your own), which the menu
  lists after them.

<a class="shot dark:sl-hidden" href="/tabletist/assets/images/macos-table-dark.webp"><img src="/tabletist/assets/images/macos-table-dark.webp" alt="The same window in the dark appearance" width="2560" height="1600" loading="lazy"></a>
<a class="shot light:sl-hidden" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="The same window in the light appearance" width="2560" height="1600" loading="lazy"></a>

Its keys are in [Keyboard shortcuts](/tabletist/keyboard-shortcuts/),
drawn as the macOS look draws them. macOS keeps :key[Cmd+Q], :key[Cmd+W],
:key[Cmd+H], :key[Cmd+Alt+H], :key[Cmd+M], :key[Cmd+Tab], :key[Cmd+Space],
:key[Ctrl+Cmd+F] and :key[Cmd+,] for itself, and the copy, paste, cut, undo,
redo and select all of every text field: none of them can be given to a
command. macOS may keep :key[Ctrl+Space] for switching input sources;
:key[Cmd+I] always reaches Tabletist for completion.

### The Keychain

A password field in the connection dialog has a **Keychain** checkbox.
Ticked, the password is kept in your keychain under the name
`dev.tabletist.Tabletist`. Not ticked, Tabletist asks for the password
when you connect.

<a class="shot" href="/tabletist/assets/images/macos-connection-edit.webp"><img src="/tabletist/assets/images/macos-connection-edit.webp" alt="The connection dialog, with a Keychain checkbox beside the password and beside the key's passphrase" width="2880" height="1800" loading="lazy"></a>

[Read about passwords](/tabletist/connections/#passwords).

### SSH agents on macOS

For an SSH tunnel that signs in with your agent, Tabletist uses the agent
`~/.ssh/config` names for the host with `IdentityAgent`, which is how
1Password's agent is found. Without one it uses `SSH_AUTH_SOCK`.
[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).

### Files on macOS

Everything Tabletist keeps is in one folder:

```text
~/Library/Application Support/dev.tabletist.Tabletist
```

It holds `settings.toml`, `connections.toml`, `known_hosts.json`, the
`themes` folder and the logs. **Settings** shows where the settings file
is, and **Reveal in Finder** takes you there.

<a class="shot" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="The Settings window, with the path of the settings file at the bottom" width="2560" height="1600" loading="lazy"></a>

[Every file is described in Files and command line](/tabletist/files-and-command-line/).

::::

::::look{win all}

## The Windows look

On Windows, Tabletist has the classic look in the Windows manner: Inter
for the interface and for the grid, Windows' own title bar, and a menu
bar.

### Install on Windows

The installer, `tabletist-v<version>-x86_64-pc-windows-msvc-setup.exe`
(or the `aarch64` one on an ARM PC), installs Tabletist for you alone,
in `%LOCALAPPDATA%\Programs\Tabletist`, and needs no administrator
rights. The `.zip` runs from any folder you extract it to. The
[Download page](/tabletist/download/#windows) has both.

Tabletist does not install its own updates on Windows: **Settings ›
Updates** says when there is a newer version, with a link to its release
on GitHub. Run the new setup program, or extract the new `.zip` in place
of the old folder.

### The window on Windows

- **The title bar is Windows' own.** Under it, the bar of the open
  connections' chips moves the window when you drag it, and a
  double-click maximizes or restores it. The title bar is drawn light or
  dark with the window.
- **A window with no tab open shows the start screen**: the database you
  are on, the tables, views and SQL editors you opened last on this
  connection, and New SQL query, Switch database and Edit connection.
  What you type goes into its search field, the same search as quick
  open (:key[Mod+P]), which opens it from anywhere.
- **Light and dark follow Windows.** Tabletist changes with Windows' app
  mode while it runs. **Settings › Appearance** can keep it light or dark
  whatever Windows says.
- **The menu bar holds the commands.** **File**, **Edit**, **View**,
  **Query**, **Window** and **Help** list the commands quick open runs,
  each with its key, and :key[Alt] with a menu's underlined letter opens
  it. **File** ends with **Settings…** and **Exit**; **Help** has
  **Keyboard Shortcuts**, **Check for Updates…** and **About Tabletist**;
  **View** has **History**, **Quick Open**, **Agents**, **Larger**,
  **Smaller** and **Actual Size**. A command that does not apply now is
  greyed.
- **The window has a scale, and the data a size of its own.**
  **Settings › Appearance › Interface scale** draws everything in the
  window larger or smaller, from 90% to 250%, on top of Windows' own
  display scale. :key[Mod+=] and :key[Mod+-] step through the scales
  (also **View › Larger** and **View › Smaller**), and :key[Mod+0]
  (**View › Actual Size**) puts back 100%. The data, grid cells, the SQL
  editor and JSON, has its size apart, from 11 to 16 points, which the
  scale multiplies; on Windows the grid is drawn in Inter, so **Data
  font** sets only the size.

Its keys are in [Keyboard shortcuts](/tabletist/keyboard-shortcuts/),
drawn as the Windows look draws them.

### Credential Manager

A password field in the connection dialog has a **Keyring** checkbox.
Ticked, the password is kept in Windows' Credential Manager, under a
name that ends `dev.tabletist.Tabletist`. Not ticked, Tabletist asks for
the password when you connect.
[Read about passwords](/tabletist/connections/#passwords).

### SSH agents on Windows

For an SSH tunnel that signs in with your agent, Tabletist uses the agent
`~/.ssh/config` names for the host with `IdentityAgent`, a named pipe.
Without one it uses Windows' OpenSSH agent
(`\\.\pipe\openssh-ssh-agent`), then Pageant. A `ProxyCommand`'s program
is started with no shell in between, as Windows' own `ssh` does.
[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).

### Files on Windows

Tabletist keeps its settings in one folder and its state in another:

```text
%APPDATA%\tabletist\Tabletist\config
%LOCALAPPDATA%\tabletist\Tabletist\data
```

The first holds `settings.toml`, `connections.toml`, `known_hosts.json`
and the `themes` folder; the second the logs, the history and
`mcp.pipe`, the name of the pipe agents reach the app by. **Settings**
shows where the settings file is, and **Show in Explorer** takes you
there.

[Every file is described in Files and command line](/tabletist/files-and-command-line/).

::::

::::look{linux all}

## The classic look on Linux

On Linux, the classic look is the macOS look's window with Windows' keys:
rounded controls, IBM Plex Sans for the interface and IBM Plex Mono for
data, and every key written with Ctrl, as Windows writes it. Every Linux
desktop starts in the Omarchy look: **Settings › Appearance › Interface**
switches to the classic look at once, and `settings.toml` keeps the
choice:

```toml
[appearance]
look = "classic"
```

### The window on Linux

- **The frame is the desktop's.** Under it, the bar of the open
  connections' chips moves the window when you drag it, and a
  double-click maximizes or restores it.
- **There is no menu bar.** Quick open (:key[Mod+P]) runs the commands:
  type `>` first to list them alone, and, with a word after it, the
  settings. :key[Mod+,] opens Settings, and :key[?] lists the keys where
  no text field has the keyboard.
- **A window with no tab open shows the start screen**: the database you
  are on, the tables, views and SQL editors you opened last on this
  connection, and New SQL query, Switch database and Edit connection.
  What you type goes into its search field, the same search as quick
  open.
- **Light or dark** is **Settings › Appearance**'s choice.
- **The window has a scale, and the data a size of its own.**
  **Settings › Appearance › Interface scale** draws everything in the
  window larger or smaller, from 90% to 250%. :key[Mod+=] and :key[Mod+-]
  step through the scales, and :key[Mod+0] puts back 100%. The data, grid
  cells, the SQL editor and JSON, has its size apart, from 11 to 16
  points, which the scale multiplies, in IBM Plex Mono or JetBrains Mono,
  which Tabletist bundles.
- **An export's toast says Show in folder**, and a file is saved through
  the desktop's save panel.

Its keys are Windows' keys:
[Keyboard shortcuts](/tabletist/keyboard-shortcuts/) draws them for this
look, and the keys the system keeps are the ones Windows keeps. In
`settings.toml`, a key written with `cmd` is Ctrl here.

::::

::::look{omarchy all}

## The Omarchy look

On Linux, Tabletist takes the Omarchy look: square corners, the keyboard
first, vim keys, and the desktop's monospace font throughout.

<a class="shot" href="/tabletist/assets/images/omarchy-workspace.webp"><img src="/tabletist/assets/images/omarchy-workspace.webp" alt="Tabletist in its Omarchy look: a table filtered with a WHERE line, a row open beside it, and key hints along the bottom" width="2880" height="1800" loading="lazy"></a>

Its keys, grouped by where they work, are in
[Keyboard shortcuts](/tabletist/keyboard-shortcuts/#the-omarchy-look).

### Themes

On Omarchy, Tabletist follows the current theme and recolors when you
switch themes, while it runs. On another Linux desktop, light or dark is
**Settings › Appearance**'s choice.

Tabletist maps an Omarchy theme onto its own palette with a template. The
one it ships is
[`contrib/omarchy/tabletist.json.tpl`](https://github.com/igor-alexandrov/tabletist/blob/main/contrib/omarchy/tabletist.json.tpl)
in the source; a `tabletist.json.tpl` of your own in
`~/.config/omarchy/themed` is used instead.

#### Pinning a theme

**Settings › Appearance** shows the theme drawn now and the palette it
gave. `l` on the theme row pins the theme Omarchy shows: Tabletist keeps
it when you switch Omarchy's theme, and `h` follows Omarchy again.

A theme can also be pinned in `settings.toml`, by the name of an Omarchy
theme, yours or one Omarchy ships:

```toml
[appearance]
theme = "Tokyo Night"
```

#### Your own colors

A palette file in the `themes` folder of Tabletist's settings folder can
replace the desktop's colors. Pin it by its file's name:

```toml
[appearance]
theme = "my-theme.json"
```

A name alone (`"my-theme"`) is an Omarchy theme's first, and the
palette's only where no Omarchy theme has it. A file or an Omarchy
theme's folder anywhere is pinned by its path, starting with `/` or `~/`:

```toml
[appearance]
theme = "~/themes/my-theme.json"
```

A pin that cannot be found or read is told in the status line once a
connection is open, and on the theme row of Settings › Appearance, and
Tabletist follows the desktop instead. The folder and the file are described in
[Files and command line](/tabletist/files-and-command-line/).

### The Settings screen

:key[Ctrl+,] opens Settings. In the Omarchy look it is a full screen with
`settings.toml` shown beside the options. Edits made to the file in your
editor are applied while Tabletist runs.

#### The font and its size

Tabletist draws in the desktop's monospace font, as fontconfig resolves
it (`omarchy font set` changes it), and **Settings › Appearance** names the
font drawn. Another font is named in `settings.toml` by its fontconfig
name; one fontconfig does not have is drawn as the system's monospace,
and the font row says so:

```toml
[appearance]
font = "Fira Code"
font_size = 15
```

The size, 9 to 32, sizes the whole window, as a terminal's font size
does: rows and panes grow with it. `h` and `l` on the size row change it,
and so do :key[Ctrl+=] and :key[Ctrl+-] anywhere in the window, which the status line
says for 4 seconds; :key[Ctrl+0], or `R` on the row, puts back 13.

<a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look: the options on the left and settings.toml on the right" width="2880" height="1800" loading="lazy"></a>

::::

::::look{linux omarchy all}

## Tabletist on Linux

Both looks run on Linux, and what follows holds in either.

### Install on Linux

The AppImage runs without installing anything, and the release archive
installs `tabletist` with an entry in the app launcher; Homebrew builds
it too. On Fedora, `sudo dnf copr enable igor-alexandrov/tabletist` and
`sudo dnf install tabletist` install it from Fedora COPR
([Download › Fedora](/tabletist/download/#fedora)), and `sudo dnf upgrade`
updates it. The [Download page](/tabletist/download/#linux) has each. The
AppImage, and `tabletist` run from the unpacked archive's folder,
install a newer version themselves from **Settings › Updates**.

### The Secret Service

A password field in the connection dialog has a :look[**Keyring**]{linux all}:look[keyring]{omarchy} checkbox.
Ticked, the password is kept by the Secret Service (GNOME Keyring,
KWallet) under `dev.tabletist.Tabletist`. Not ticked, Tabletist asks for
the password when you connect.
[Read about passwords](/tabletist/connections/#passwords).

### SSH agents on Linux

For an SSH tunnel that signs in with your agent, Tabletist uses the agent
`~/.ssh/config` names for the host with `IdentityAgent`, which is how
1Password's agent is found. Without one it uses `SSH_AUTH_SOCK`.
[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).

### Files on Linux

Tabletist keeps its settings in one folder and its state in another:

```text
~/.config/tabletist
~/.local/state/tabletist
```

`XDG_CONFIG_HOME` and `XDG_STATE_HOME` move them. The first holds
`settings.toml`, `connections.toml`, `known_hosts.json` and the `themes`
folder; the second the logs and the history.
:look[**Settings** shows where the settings file is, and **Show in folder** takes you there.]{linux all}:look[In Settings, :key[Ctrl+E] opens `settings.toml` in your editor.]{omarchy}

[Every file is described in Files and command line](/tabletist/files-and-command-line/).

::::
