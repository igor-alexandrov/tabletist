---
title: The settings file
description: How Tabletist reads and watches settings.toml, and every key with its values and default.
---

Settings are kept in `settings.toml`, which is safe to edit by hand.
Tabletist watches the file and applies your edits while it runs. The file
holds only what differs from the defaults. Until you change an option
there is no file, and one the app writes starts with a header line. Here
is every key at its default (`group_digits`, `theme`, `font`, `font_size`,
`zebra`, `keys`, `line_numbers` and `keywords` have none of their own:
they follow the look):

```toml
[interface]
language = "system"

[startup]
on_launch = "restore"
restore_tabs = true

[data]
page_size = 1000
timestamps = "second"
tz = "system"
value_tags = true
date_picker = true

[safety]
production_read_only = true
confirm_close_edits = true
idle_disconnect = "30m"

[sidebar]
show_system_schemas = false

[editor.run]
new_tab = "read-only"
limit = 1000
timeout = "30s"
run = "statement"
confirm_unsafe_writes = true

[editor.typing]
indent = 2
autocomplete = "typing"
close_pairs = true
highlight_line = true
wrap = false

[editor.format]
commas = "trailing"

[editor.history]
keep = 1000

[mcp]
enabled = false
log_days = 30
notify = true

[appearance]
ui_scale = 1.0

[appearance.grid]
row_height = "regular"
column_types = true
table_list = "tree"

[appearance.env]
bar = "tint"

[updates]
check = "daily"

[ai]
enabled = true
provider = "anthropic"
api_key = "keyring"
```

| Key | Values | Default |
| --- | --- | --- |
| `interface.language` | `"system"`, `"en"`, `"pt-BR"` or `"ru"`, in any case; a regional tag of one of them, such as `"ru-RU"`, reads as that language, and any Portuguese tag (`"pt"`, `"pt-PT"`) reads as Brazilian Portuguese. `"system"` follows the system's first language where Tabletist has a translation of it, and is English otherwise; a later language in the system's list is never used in its place. A language Tabletist has no translation of is a line that cannot be read | `"system"` |
| `startup.on_launch` | `"restore"`, `"connections"` or `"conn:<id>"`, a saved connection's `id` from `connections.toml`. Tabletist writes the connection's name in a comment beside it, `on_launch = "conn:6a0c…"  # Bookshop`, and replaces whatever comment is beside it each time it sets the key, and again when that connection is renamed | `"restore"` |
| `startup.restore_tabs` | `true` or `false`. Whether a connection opens again the table tabs, sorts and filters its window last had, kept in `session.json`; at launch each window has its own back, two windows of one connection too. Also whether its SQL editors are kept, in `scripts.json`, and opened again. The row panel, and at launch the database each window was on, come back either way | `true` |
| `data.page_size` | 10 to 10000. A table takes a new size when it next loads (opened, refreshed, sorted, filtered or reconnected), not while you page through it | `1000` |
| `data.timestamps` | `"second"` or `"full"` | `"second"` |
| `data.tz` | `"system"`, `"utc"` or a zone such as `"America/New_York"`. A name the zone database does not know is a line that cannot be read. A PostgreSQL `timestamptz` value is shown and edited in this zone, a copy gives it as the server sent it, and one you type without an offset is sent with this zone's | `"system"` |
| `data.group_digits` | `true` or `false` | :look[Not set: grouped on macOS and Windows, not in the Omarchy look]{all}:look[Not set: grouped]{mac win linux}:look[Not set: not grouped]{omarchy} |
| `data.value_tags` | `true` or `false` | `true` |
| `data.date_picker` | `true` or `false`. The calendar (the month and the time fields) under the editor of a date, a time or a timestamp; the line that says what is stored shows either way. :look[`:set calendar` and `:set nocalendar` set it in the Omarchy look]{omarchy all} | `true` |
| `safety.production_read_only` | `true` or `false`. Where the **Open read-only** box of a new production connection starts; the connection is saved with its box set, so a change here changes no saved connection | `true` |
| `safety.confirm_close_edits` | `true` asks before pending changes are dropped; `false` discards them without asking. While a save runs, what would drop them does nothing until it ends, and closing the window asks either way | `true` |
| `safety.idle_disconnect` | `"never"`, `"5m"`, `"15m"`, `"30m"`, `"1h"` or `"4h"`. A connection left unused that long has its server session closed; its tabs stay as they were, and it connects again when you next refresh, page, open a table, run or save. Never while changes are pending or something is still loading, running or saving | `"30m"` |
| `sidebar.show_system_schemas` | `true` shows schemas such as `pg_catalog` and `information_schema` | `false` |
| `editor.run.new_tab` | `"read-only"` or `"connection"` | `"read-only"` |
| `editor.run.limit` | 1 to 10000 rows for each statement, or `0` for no limit | `1000` |
| `editor.run.timeout` | `"1s"` … `"3600s"` or `"1m"` … `"60m"`, or `"off"`. A longer one is a line that cannot be read | `"30s"` |
| `editor.run.run` | `"statement"` or `"all"`: what :key[Mod+Enter]{omarchy="Ctrl+Enter"} runs | `"statement"` |
| `editor.run.confirm_unsafe_writes` | `true` or `false` | `true` |
| `editor.typing.keys` | `"standard"` or `"vim"` | :look[Not set: standard on macOS and Windows, vim in the Omarchy look]{all}:look[Not set: standard]{mac win linux}:look[Not set: vim]{omarchy} |
| `editor.typing.indent` | `2`, `4` or `"tab"` | `2` |
| `editor.typing.autocomplete` | `"typing"`, `"manual"` or `"off"` | `"typing"` |
| `editor.typing.close_pairs` | `true` or `false` | `true` |
| `editor.typing.line_numbers` | `"absolute"`, `"relative"` or `"off"` | :look[Not set: absolute on macOS and Windows, relative in the Omarchy look]{all}:look[Not set: absolute]{mac win linux}:look[Not set: relative]{omarchy} |
| `editor.typing.highlight_line` | `true` or `false` | `true` |
| `editor.typing.wrap` | `true` or `false` | `false` |
| `editor.format.keywords` | `"upper"`, `"lower"` or `"keep"` | :look[Not set: upper on macOS and Windows, lower in the Omarchy look]{all}:look[Not set: upper]{mac win linux}:look[Not set: lower]{omarchy} |
| `editor.format.commas` | `"trailing"` or `"leading"` | `"trailing"` |
| `editor.history.keep` | 0 to 100000 statements kept for each connection, from every source; `0` keeps none. A smaller number deletes the oldest past it | `1000` |
| `appearance.look` | `"classic"` or `"omarchy"`. Written once you set it; an edit of the file switches the window at once | Not set: the system's own look, the Omarchy look on Linux |
| `appearance.ui_scale` | `0.9`, `1.0`, `1.1`, `1.25`, `1.5`, `1.75`, `2.0` or `2.5`, where **Interface** is Classic, on every system. The `interface_size` of older versions (`"small"`, `"default"`, `"large"`) is read as `0.9`, `1.0` and `1.1`, and the first start writes it as `ui_scale` in its place; `"default"` leaves no line at all, since `1.0` is not written. Where the file has both, `ui_scale` is read and `interface_size` stays until the scale is next changed. Any other value is reported and read as if the line were not there: an `interface_size` beside it stands for it, and neither line moves until the scale is changed; with none, a start draws 100% and a live edit keeps the last good scale | `1.0` |
| `appearance.font` | :look[On macOS the data's face, `"IBM Plex Mono"`, `"JetBrains Mono"` or the family name of an installed font (`"Menlo"`); `"monospace"` is IBM Plex Mono too, and a name no installed font has is drawn as IBM Plex Mono, which the window says. Linux's classic look offers `"IBM Plex Mono"` and `"JetBrains Mono"`, and draws another name the file gives as fontconfig finds it. Windows draws its data in Inter, whatever it says.]{mac win linux all} :look[In the Omarchy look a fontconfig name (`"Fira Code"`); `"monospace"` is the system's.]{omarchy all} Written once you set it | :look[Not set: IBM Plex Mono, or the system's monospace]{all}:look[Not set: IBM Plex Mono]{mac linux}:look[Not set: IBM Plex Mono, which Windows draws in Inter]{win}:look[Not set: the system's monospace]{omarchy} |
| `appearance.font_size` | Points, whole or by halves (`13`, `12.5`). :look[On macOS and Windows the data's, 11 to 16; in the Omarchy look all of it, 9 to 32.]{all}:look[The data's, 11 to 16.]{mac win linux}:look[All of it, 9 to 32.]{omarchy} A size past a look's range is drawn at its nearest end. Written once you set it | :look[Not set: 12.5 on macOS and Windows, 13 in the Omarchy look]{all}:look[Not set: 12.5]{mac win linux}:look[Not set: 13]{omarchy} |
| `appearance.theme` | :look[On macOS and Windows `"system"`, `"light"` or `"dark"`.]{mac win all}:look[`"system"`, `"light"` or `"dark"`.]{linux} :look[In the Omarchy look `"omarchy"`, or a theme to pin: an Omarchy theme's name (`"Tokyo Night"`), a palette file in the `themes` folder (`"Nord.json"`; its name alone where no Omarchy theme has it), or a path that starts with `/` or `~/` to a palette file or an Omarchy theme's folder.]{omarchy all} A value meant for the other looks is drawn as not set and stays in the file | :look[Not set: the system's light or dark, or the Omarchy theme]{all}:look[Not set: the system's light or dark]{mac win linux}:look[Not set: the Omarchy theme]{omarchy} |
| `appearance.grid.row_height` | `"compact"`, `"regular"` or `"roomy"` | `"regular"` |
| `appearance.grid.zebra` | `true` or `false`. Written once you set it; without it, the look's default | :look[Not set: off on macOS and Windows, on in the Omarchy look]{all}:look[Not set: off]{mac win linux}:look[Not set: on]{omarchy} |
| `appearance.grid.column_types` | `true` or `false` | `true` |
| `appearance.grid.table_list` | `"tree"` or `"flat"`: how a connection lists its tables until you switch its own | `"tree"` |
| `appearance.env.bar` | `"tint"` or `"label"`. Production is tinted either way | `"tint"` |
| `mcp.enabled` | `true` lets the command line and agents reach the connections you open to them: **Allow programmatic access**. The `mcp` name is from before the command line, and stays | `false` |
| `mcp.log_days` | 1 to 3650 days. How long the log of calls keeps a call | `30` |
| `mcp.notify` | `true` tells you when an agent connects: a notification on Linux, the Dock icon bouncing on macOS, the taskbar button flashing on Windows | `true` |
| `mcp.keep_published_values` | `true` lets the log of calls keep the values of a published query's run whose caller gave `--reference`: encrypted with a key in the system's keyring, for as long as the log keeps the call. Without it they are never kept, and turned off again it closes those kept before. Turned on in the file, it is held until you keep it in the app | `false` |
| `updates.check` | `"daily"`, `"weekly"` or `"never"`. `"never"` checks only when you ask | `"daily"` |
| `updates.skip` | A version, `"0.4.0"` (a `v` before it is read too): the one **Skip this version** stops offering. An empty string skips none | Not set |
| `ai.enabled` | `true` or `false`: whether the AI assistant is offered. **Settings › AI assistant** sets up and tests a key either way | `true` |
| `ai.provider` | `"anthropic"`. Another name is a line that cannot be read | `"anthropic"` |
| `ai.model` | A model's id as the provider names it, such as `"claude-opus-5-5"`: up to 100 bytes (100 characters of plain Latin text), with no whitespace or control character in it. Another value is a line that cannot be read | Not set: the provider's default |
| `ai.api_key` | `"keyring"` or `"command"`: where the provider's API key is read from, never the key itself. A key pasted here is a line that cannot be read | `"keyring"` |
| `ai.api_key_command` | With `api_key = "command"`: the program that prints the key and its arguments, a list of strings, as a connection's [`password_command`](/connections-file/) is. A list with a line that cannot be read is ignored whole | Not set |
| `connections.group_by` | `"groups"` or `"environment"`: how the connection picker heads its connections. Tabletist sets it when you switch the picker between **Groups** and **Environment** :look[(`g` in the Omarchy look)]{omarchy all} | `"groups"` |

The API key is never written to `settings.toml`: **Settings › AI
assistant** keeps it in the system's keyring, and `api_key_command` names
a program that prints it. `api_key` and `api_key_command` are set only in
the file.

`show_system_schemas` is set only in the file, and so is a pin by a
name or a path other than the Omarchy theme of the moment, and a font by
its fontconfig name. The SQL editor's **Limit** and **Timeout** menus set
`editor.run.limit` and `editor.run.timeout`, which every open SQL editor
follows. The size keys, wherever the keyboard is, set
:look[`ui_scale` on macOS (Cmd+= Cmd+- Cmd+0) and Windows (Ctrl+= Ctrl+- Ctrl+0), and `font_size` in the Omarchy look (`ctrl+=` `ctrl+-` `ctrl+0`)]{all}:look[`ui_scale` (:key[Mod+=] :key[Mod+-] :key[Mod+0])]{mac win linux}:look[`font_size` (:key[Ctrl+=] :key[Ctrl+-] :key[Ctrl+0])]{omarchy}.

A line that cannot be read is ignored and reported in the Settings window,
and its key keeps its last good value: the one it had before the edit, or
its default when Tabletist starts. When you change an option in the app,
only its key is written: set back to its default, the key is taken out of
the file, and otherwise it gets the new value where it is, or goes at the
end of its table. Your comments (but not the one beside `startup.on_launch`, which is
Tabletist's), the order of your keys, the lines that
could not be read and keys Tabletist does not know all stay as you wrote
them. The one exception is a table written inline (`data = { … }`) or
with dotted keys (`data.page_size = 500`): a key added to it or taken out
of it writes the whole file again, without your comments. So does
clearing a key whose default is no line (`ai.model`, `updates.skip`) where
the file gives that key twice. **Export…**
saves a copy of the file as it is.

## The keys

The keys changed in **Settings › Keyboard** are kept in tables of their
own: one for each scope that holds a change, and only what differs from
the defaults.

```toml
[keys.table]
"cmd+alt+d" = "delete_row"

[keys.editor]
"f5" = "format"  # after swap · was run_all
"cmd+shift+f" = "run_all"

[keys.unbind]
table = ["cmd+'"]
```

A line gives a command keys in a scope: the keys, then the command's id,
its name in snake case (`delete_row`, `run_all`, `open_referenced_row`,
`toggle_sidebar`). :look[`:keys default` in the Omarchy look lists every one with its keys.]{omarchy all} Keys are what is held, `cmd`, `ctrl`, `alt` and `shift`,
joined by `+`, then the key: a letter or a digit, one of `,` `.` `'` `[`
`]` `/` `=` `-` `;` `` ` `` `\`, or one of `enter`, `esc`, `tab`, `space`,
`backspace`, `delete`, `up`, `down`, `left`, `right`, `home`, `end`,
`pgup`, `pgdn` and `f1` to `f19`. :look[On Windows `cmd` is Ctrl.]{win all}:look[`cmd` is Ctrl.]{linux}
:look[The Omarchy look also takes typed keys (`gd`, `D`) and lines of its prompt (`:w`).]{omarchy all}
:look[The window writes the Mac's keys as symbols (⌥⌘D); the file never does.]{mac all}

| Scope | Table on macOS and Windows | Table in the Omarchy look |
| --- | --- | --- |
| The whole window | `global` | `window` |
| The connection picker | `connections` | `connections` |
| The sidebar | `sidebar` | `navigate` |
| A table's rows | `table` | `grid` |
| A cell's editor | `cell` | `edit` |
| The row panel | `inspector` | `inspector` |
| The SQL editor | `editor` | `sql` |
| A SQL editor's result | `results` | `results` |
| The Agents tab | `agents` | `agents` |
| The start screen | `start` | `start` |
| The History tab | `history` | `history` |

Each look reads the other's names too; a table Tabletist adds has the
name of the look it runs in. A line's keys take the place of the
command's keys of their kind in that scope: a chord of its chords, typed
keys of its typed keys, a line of its
lines:look[, so `"ctrl+alt+s" = "save_changes"` in the Omarchy look leaves `:w` as it is]{omarchy all}.
`[keys.unbind]` lists, by scope, default keys that do nothing; a command
whose keys are all there has none. A swap writes both lines, the moved one
with a comment that says whose keys they were.

A line is ignored, the command keeps its default keys, and the line is
reported :look[(red in the Omarchy look's file pane, by its number in the window's footer on macOS and Windows)]{all}:look[(by its number in the window's footer)]{mac win linux}:look[(red in the file pane)]{omarchy} when:

- its table, its keys or its command is one Tabletist does not know;
- the command has no keys in that scope, or its keys cannot be changed:
  the keys that move, a range of digits :look[(Cmd+1 to 9)]{all}:look[(:key[Mod+1 to 9])]{mac win linux}:look[(:key[Ctrl+Shift+1 to 9])]{omarchy}, a key that works only
  while something shows (the completion list, the large editor);
- the keys are of a kind the command is not read by in the look;
- :look[the system keeps them: on macOS Cmd+Q, Cmd+W, Cmd+H, Cmd+Option+H, Cmd+M, Cmd+Tab, Cmd+Space, Ctrl+Cmd+F, Cmd+, and Cmd+C, Cmd+V, Cmd+X, Cmd+Z, Cmd+Shift+Z, Cmd+A; on Windows Alt+F4 and Ctrl+C, Ctrl+V, Ctrl+X, Ctrl+Z, Ctrl+Shift+Z, Ctrl+A. On macOS and Windows a key alone needs Cmd, Ctrl or Alt with it, or is a function key;]{all}:look[the system keeps them: :key[Cmd+Q], :key[Cmd+W], :key[Cmd+H], :key[Cmd+Option+H], :key[Cmd+M], :key[Cmd+Tab], :key[Cmd+Space], :key[Ctrl+Cmd+F], :key[Cmd+,] and :key[Cmd+C], :key[Cmd+V], :key[Cmd+X], :key[Cmd+Z], :key[Cmd+Shift+Z], :key[Cmd+A]. A key alone needs :key[Cmd], :key[Ctrl] or :key[Option] with it, or is a function key;]{mac}:look[the system keeps them: :key[Alt+F4] and :key[Ctrl+C], :key[Ctrl+V], :key[Ctrl+X], :key[Ctrl+Z], :key[Ctrl+Shift+Z], :key[Ctrl+A]. A key alone needs :key[Ctrl] or :key[Alt] with it, or is a function key;]{win linux}
- :look[in the Omarchy look they hold Super, are Esc, are one of vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are letters that start with a digit;]{all}:look[they hold :key[Super], are :key[Esc], are one of vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`, `ctrl+r`) in an editor, or are letters that start with a digit;]{omarchy}
- another command has them where both work: in the same scope, or in the
  whole window. Of two lines, the later gives way. Two lines that trade
  keys stand together.

Tabletist never writes over a line it could not read. **Reset all…** takes
every `[keys.…]` table out of the file, with the lines in them it could not
read, and nothing else. Neither **Export cheat sheet** nor `:keys default`
writes to `settings.toml`.

A file an older version wrote holds every key, at the values it had then,
the defaults of that time too (`page_size = 300`, `group_digits = false`).
Those stay until you change them: take a key out of the file, or reset the
tab, to have today's default. An older file's `editor.sql_limit` and
`editor.sql_timeout_secs` are read while the file has no
`editor.run.limit` and `editor.run.timeout` (a timeout over an hour as an
hour), and give way to them the first time you set the limit or the
timeout.
