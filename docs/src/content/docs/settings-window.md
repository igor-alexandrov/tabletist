---
title: The Settings window
description: Every option of the Settings window, pane by pane, with its choices and its default.
---

:key[Mod+,]{omarchy="Ctrl+,"} opens Settings. Changes apply right away. This page lists
every option of the window, with its choices and its default.

:look[In the macOS, Windows and Linux classic looks Settings opens on **Changed** when an option or a shortcut differs from its default, and on **General** when none does. The Omarchy look has no Changed pane yet, and opens on General.]{all}:look[Settings opens on **Changed** when an option or a shortcut differs from its default, and on **General** when none does.]{mac win linux}:look[Settings opens on **General**. The Omarchy look has no Changed pane yet.]{omarchy}
Opened for a pane, it shows that one whatever differs: **Check for
Updates…** shows Updates, a History tab's link shows Editor, an agent's
tab shows Agents, and quick open the pane of the option it found.

::::look{mac win linux all}
### The Changed pane

:look[In the macOS, Windows and Linux classic looks, **Changed**]{all}:look[**Changed**]{mac win linux}
stands first in the list of panes, with how many rows differ. It lists
every option and shortcut that differs from its default, from all panes,
each under its pane's name and a link that opens that pane. A row has
its control, as its own pane has it, its default, and a button that
resets it. An option set to what the look shows anyway, such as Theme
set to System, does not differ. The data font's face and its size are a
row each; Windows, which offers no face, lists the size alone.

A row you reset, or set back to its default by its control, stays listed
until you show another pane: dimmed, with what it is back to and
**Undo**, which puts back what it had. A shortcut whose default keys
another row was given is reset as far as it can go: those keys stay with
that row, the shortcut keeps its other keys, and **Undo** stands where
its reset button was. An edit of the settings file that changes a row
takes its Undo away; for a shortcut, a change to its keys in any look
does.

:::caution
Where **Keep query history** keeps more than its default, or is Don't
keep, its reset button asks first: the statements of each connection
past the default's number are deleted, and **Undo** sets the number
back, not them. Its **Undo** asks too where it would keep fewer than
now.
:::

**Reset all…** asks first, and says how many rows it resets. It leaves
**Language**, **Interface** and **Allow programmatic access** as they are,
as each pane's Reset to defaults does, and **Keep query history** too:
brought down, it would delete saved queries. The question says so when
one of them differs, and each keeps its own reset button. Each row it resets stays listed with its Undo. An edit
of the settings file that changes which rows it would reset puts the
question away; ask again to see the rows of now.

In a narrow window the Default column goes first, and the reset button's
name says the default; narrower still, each row puts its label on a
line of its own, over its control and its reset button.
::::

<a class="shot" href="/assets/images/macos-settings.webp"><img src="/assets/images/macos-settings.webp" alt="The Settings window with its General options" width="2560" height="1600" loading="lazy"></a>

| Option | Choices | Default |
| --- | --- | --- |
| **Language** | System, English, Português (Brasil) or Русский. Menus, labels and messages change at once; data, SQL, keys and `:` commands stay as they are. System follows the first language of your system (macOS's Language & Region, `$LANG` and its kin on Linux, Windows's display language), where Tabletist has a translation of it; for any other language Tabletist is in English, the menu shows English, and the line under the label says the language is not translated yet. :look[**Help translate** opens [Translating](/translating/); on Omarchy the row's hint names the catalogs' folder, `assets/i18n`, instead.]{all}:look[**Help translate** opens [Translating](/translating/).]{mac win linux}:look[The row's hint names the catalogs' folder, `assets/i18n`.]{omarchy} **Reset to defaults** leaves the language as it is | System |
| **On launch** | Restore last session, Show Connections, or a saved connection, each listed with its server and database. Restore opens again the connection windows open when Tabletist last quit, in their order, each on the database it was on, connecting and asking for what it needs (a connection with its password [in 1Password](/connections/#when-1password-is-asked) waits for **Reconnect** instead); with nothing kept, it shows Connections. If the chosen connection was deleted outside Tabletist, Tabletist shows Connections, says so once, and sets this back to Show Connections; deleting it in Tabletist sets it back at once. `--demo` starts as it always does | Restore last session |
| **Restore tabs and filters** | On or off. On, a connection that opens, at launch or from Connections, opens again the table and view tabs its window had when it last closed on that database (or SQLite file), each with its sort and filters; at launch each window has its own back, on the database it was on, two windows of one connection too. The one in front loads, and each other when you first show it. Its [SQL editors](/sql-editor/#what-is-kept) come back too, with their scripts. Off, a connection opens with its tables in the sidebar and no tab, and no script is kept | On |
| **Rows per page** | 100, 500, 1,000, 5,000 or 10,000. A table takes a new size when it next loads, not while you page through it | 1,000 |
| **Timestamps** | To the second, or full precision | To the second |
| :look[**Time zone for timestamptz**]{mac win linux all}:look[**timestamptz zone**]{omarchy} | System, UTC or any zone. A PostgreSQL `timestamptz` is shown in this zone, a copy gives the value as the server sent it, and a value you type without an offset is sent with this zone's. The time a UUIDv7 or a ULID [was made](/browsing-data/#the-data-grid) is in it too, on every database. :look[In the Omarchy look `h`/`l` choose System, UTC or the last zone the file named; any other zone is set in the file]{omarchy all} | System |
| **Numbers** | `1,240.50` or `1240.50`. Grouping is for display only: a copy gives the raw value | :look[`1,240.50` on macOS and Windows, `1240.50` in the Omarchy look]{all}:look[`1,240.50`]{mac win linux}:look[`1240.50`]{omarchy} |
| **Value tags** | Colors for enum, CHECK and boolean columns | On |
| :look[**Show a calendar when editing dates**]{mac win linux all}:look[**calendar for dates**]{omarchy} | On or off. On, the month and the time fields stand under the editor of a date, a time or a timestamp (a date has no time fields, a time no month), with the line that says what is stored; off, the line alone. :look[In the Omarchy look `:set calendar` and `:set nocalendar` set it too]{omarchy all} | On |
| :look[**New production connections open read-only**]{mac win linux all}:look[**production opens read-only**]{omarchy} | On or off: where the **Open read-only** box of a new production connection starts. A connection you saved keeps its own box | On |
| :look[**Ask before closing with unsaved edits**]{mac win linux all}:look[**confirm close with edits**]{omarchy} | On or off. Off, closing a table, its connection or the window, or loading another page of it, discards its pending changes without asking | On |
| **Disconnect when idle** | Never, or after 5, 15 or 30 minutes, 1 hour or 4 hours unused. The server session is closed; the tabs stay, and the connection connects again when something next needs it: a refresh, a page, a table opened, a run or a save | After 30 min |

A second pane, **Appearance**, sets the look, the theme, the text, and how
the grids and the connection bar are drawn. Each change shows in every open window
at once, and in the preview under the options: two rows of a table under
the bar of a dev connection, drawn as the grid and the bar are. Its rows
are made in the app, so it needs no connection and reads no database.

:::look{all}
Where the pane says macOS and Windows, it means their look, which Linux has
too when **Interface** is Classic; Omarchy means the Omarchy look on any
system.
:::

| Option | Choices | Default |
| --- | --- | --- |
| **Interface** | Classic or Omarchy. Classic is the system's own look: macOS's on a Mac, Windows' on Windows, and on Linux macOS's with its keys written with Ctrl. The window changes at once, and Settings stays open on Appearance. :look[In the classic look the control is beside the theme's tiles; in the Omarchy look it is the first row.]{all}:look[The control is beside the theme's tiles.]{mac win linux}:look[The control is the first row.]{omarchy} Reset to defaults leaves it as it is | Omarchy on Linux, Classic on macOS and Windows |
| :look[**Theme** (macOS and Windows)]{all}:look[**Theme**]{mac win linux} | System, Light or Dark. System follows the system's light or dark as it changes, Auto on macOS too | System |
| :look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy} | Follow Omarchy, or pin the theme it shows now, which then stays when Omarchy switches. The row says the theme drawn, and under it the palette it gave | Follow Omarchy |
| :look[**Interface scale** (macOS and Windows)]{all}:look[**Interface scale**]{mac win linux} | 90%, 100%, 110%, 125%, 150%, 175%, 200% or 250%: everything in the window, its text, controls, rows and spacing, on top of the display's own scale. The menu gives the body text each comes to, 12 to 33 px. :key[Mod+=] and :key[Mod+-] step through them anywhere in the window, and :key[Mod+0] puts back 100% | 100% |
| :look[**Data font** (macOS and Windows)]{all}:look[**Data font**]{mac win linux} | :look[The face of grid cells, the SQL editor and JSON on macOS, IBM Plex Mono or JetBrains Mono, or an installed monospace font, listed after them (Windows draws its data in Inter, and offers none), and its size, 11 to 16 points by halves.]{mac win all}:look[The face of grid cells, the SQL editor and JSON, IBM Plex Mono or JetBrains Mono, and its size, 11 to 16 points by halves.]{linux} The interface scale applies on top: 12.5 points at 150% is drawn at 18.75 px | IBM Plex Mono, 12.5 pt |
| :look[**Font** (Omarchy)]{all}:look[**Font**]{omarchy} | The system's monospace, as fontconfig resolves it, or a font you name in the file by its fontconfig name. The row says the font drawn; one fontconfig does not have is drawn as the system's monospace, and the row says so | System monospace |
| :look[**Size** (Omarchy)]{all}:look[**Size**]{omarchy} | 9 to 32 points: everything in the window, which is drawn larger or smaller as a terminal's text is. :key[Ctrl+=] and :key[Ctrl+-] step it anywhere in the window, and :key[Ctrl+0] puts back 13 | 13 |
| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win linux}:look[**row height**]{omarchy} | Compact, Regular or Roomy. :look[On macOS and Windows a step of 8 points either side of Regular, and taller where a large data size needs it; in the Omarchy look one, one and a half or two lines.]{all}:look[A step of 8 points either side of Regular, and taller where a large data size needs it.]{mac win linux}:look[One, one and a half or two lines.]{omarchy} The grid keeps the row at its top | Regular |
| :look[**Alternate row shading** (Omarchy: alternate rows)]{all}:look[**Alternate row shading**]{mac win linux}:look[**alternate rows**]{omarchy} | On or off, in the table grid and the SQL editor's results | :look[Off on macOS and Windows, on in the Omarchy look]{all}:look[Off]{mac win linux}:look[On]{omarchy} |
| :look[**Show column types** (Omarchy: column types)]{all}:look[**Show column types**]{mac win linux}:look[**column types**]{omarchy} | On or off: the second line of the grid's header | On |
| **Table list** | :look[Grouped by prefix (Omarchy: tree) or Flat]{all}:look[Grouped by prefix or Flat]{mac win linux}:look[tree or flat]{omarchy}. The default for a connection whose list you have not switched; the sidebar's switch :look[(Omarchy: `t`)]{all}:look[(`t`)]{omarchy} sets the connection's own | :look[Grouped by prefix]{mac win linux all}:look[tree]{omarchy} |
| :look[**Window header** (Omarchy: connection bar)]{all}:look[**Window header**]{mac win linux}:look[**connection bar**]{omarchy} | :look[Tint + stripe (Omarchy: tint + label), or Stripe only (Omarchy: label only)]{all}:look[Tint + stripe, or Stripe only]{mac win linux}:look[tint + label, or label only]{omarchy}. Production keeps its tint either way | :look[Tint + stripe]{mac win linux all}:look[tint + label]{omarchy} |

A third pane, **Editor**, sets how the SQL editor runs and types. Every
open SQL editor follows each change at once, and so does the preview
under the options: the SQL editor itself over a query of the Bookshop's,
laid out as Format would with the Keywords, Commas and Indent set (its
`CASE` stands in two or four: a tab looks as four spaces), and showing
the keybindings' cursor, the line numbers, the cursor's line and wrap as
set. It can be read, selected and copied, not changed, and it never
reaches a database. While it has the keyboard its border is in the
accent, and :key[Esc] gives the keyboard back before a second closes the
window:look[; on the Omarchy screen its letters are the preview's then, and only :key[Ctrl+E] and the pane keys are the screen's]{omarchy all}.

| Option | Choices | Default |
| --- | --- | --- |
| **New tabs run in** | Read-only transaction, or Follow connection. Read-only: a new SQL editor opens in Read-only on every connection, and its switch can still set it to Read-write. Follow connection: it opens in Read-write on a writable connection that is not production, as the [SQL editor guide](/sql-editor/#read-only-and-read-write) says. A connection that opens read-only keeps every editor read-only either way. A change is for the tabs opened after it | Read-only transaction |
| **Row limit** | 100, 500, 1,000, 5,000 or 10,000 rows for each statement, or No limit. The rows past the limit are not fetched; nothing is added to your SQL. **Show all** under a cut result fetches the rest | 1,000 |
| **Timeout** | 5, 15 or 30 seconds, 1 or 5 minutes, or Off. A run still going then is cancelled and rolled back; Cancel works either way. **Run without timeout** runs a stopped run again with none | 30 s |
| :look[**⌘↩ runs** (Omarchy: ctrl+enter runs)]{all}:look[**⌘↩ runs**]{mac}:look[**Ctrl+Enter runs**]{win linux}:look[**ctrl+enter runs**]{omarchy} | Statement at cursor, or Whole tab: every statement in order, stopping at the first error. A selection (with vim keys, a visual selection) always runs what it selects, whichever is set | Statement at cursor |
| :look[**Confirm UPDATE or DELETE without WHERE** (Omarchy: confirm write without where)]{all}:look[**Confirm UPDATE or DELETE without WHERE**]{mac win linux}:look[**confirm write without where**]{omarchy} | On or off. On, a run in Read-write asks before it sends an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a `WHERE` inside a subquery does not count; on MySQL, an inner join of the table with its `ON` counts as one; an `UPDATE` or a `DELETE` inside a `WITH` is asked about too): "Update every row in book_covers?", with about how many rows the table holds by the database's statistics, where the sidebar has loaded that count (SQLite keeps none). Cancel :look[(Omarchy: `n`, Enter or Esc)]{all}:look[(`n`, :key[Enter] or :key[Esc])]{omarchy} sends nothing; Run anyway :look[(Omarchy: `y`)]{all}:look[(`y`)]{omarchy} runs it. A `TRUNCATE` asks either way. A tab in Read-only never asks: its runs cannot write | On |
| **Keybindings** | Standard or Vim. Vim gives the SQL editor vim's normal, insert and visual modes, as the [SQL editor guide](/sql-editor/#vim) lists them, with the mode at the start of :look[the status line (macOS and Windows: of the footer)]{all}:look[the footer]{mac win linux}:look[the status line]{omarchy}. A change applies to the open editors at once, and one in insert mode goes to normal mode | :look[Standard on macOS and Windows, Vim in the Omarchy look]{all}:look[Standard]{mac win linux}:look[Vim]{omarchy} |
| **Indent** | 2 spaces, 4 spaces or Tab: what :key[Tab] puts in at the cursor, or at the start of every line a selection touches, and :key[Shift+Tab] takes off them (with [vim keys](/sql-editor/#vim), `>` and `<` too); and how far Format sets a `CASE`'s `WHEN` and `ELSE` in (four for Tab: the layout is set in spaces), as the preview's `CASE` shows. :key[Enter] keeps the indentation the line has, whatever is set | 2 spaces |
| **Autocomplete** | As you type, On Ctrl+Space (the list opens only when you ask), or Off. Keywords are offered in the case **Keywords** sets, upper case with Keep | As you type |
| :look[**Close brackets and quotes** (Omarchy: close brackets)]{all}:look[**Close brackets and quotes**]{mac win linux}:look[**close brackets**]{omarchy} | On or off. On, `(`, `[`, `{` and a quote (and a backtick, which quotes names on MySQL and SQLite) get their closing one after the cursor where nothing follows that it would split off. A quote is not paired inside a word, right after the same quote, or inside a string, a quoted name or a comment. A closing one typed before its twin steps over it, and :key[Backspace] takes both out while the pair is empty. Typed over a selection, the two go round it, which stays selected and undoes in one step. A paste, an input method's text, or two characters arriving at once go in as they come | On |
| **Line numbers** | :look[On or off on macOS and Windows; relative, absolute or off in the Omarchy look]{all}:look[On or off]{mac win linux}:look[Relative, absolute or off]{omarchy}. :look[On writes `absolute`; a `relative` set in the file shows as on and stays]{mac win linux all} | :look[On (absolute) on macOS and Windows, relative in the Omarchy look]{all}:look[On (absolute)]{mac win linux}:look[Relative]{omarchy} |
| :look[**Current line highlight** (macOS and Windows)]{all}:look[**Current line highlight**]{mac win linux} | On or off: the line the cursor is on is filled while the editor has the keyboard (in the preview, with the keyboard or without it). Off, no line is filled, in the preview either. :look[The Omarchy look has no row: it follows the key, set in the file]{all} | On |
| **Wrap** | On or off. On, a line longer than the editor wraps at its width and the editor scrolls down alone. The line keeps one number, on its first row, and a click in the gutter beside any of its rows puts the cursor at its start. Off, long lines scroll sideways | Off |
| :look[**Keywords** (in Format · Cmd/Ctrl+Shift+F; Omarchy: format · `=` in normal mode)]{all}:look[**Keywords** (in Format · :key[Mod+Shift+F])]{mac win linux}:look[**Keywords** (in format · `=` in normal mode)]{omarchy} | UPPERCASE, lowercase or Keep: the case Format writes reserved words in. Keep leaves them as you typed them. Names, strings and comments never change | :look[UPPERCASE on macOS and Windows, lowercase in the Omarchy look]{all}:look[UPPERCASE]{mac win linux}:look[lowercase]{omarchy} |
| **Commas** | Trailing (at the end of an item's line) or Leading (at the start of the next item's, on the edge of the river), in the lists Format breaks: a `SELECT`'s and a `WITH`'s. A comma with a comment after it, on its line or the next, stays at the end of its line | Trailing |
| :look[**Keep query history** (Omarchy: keep)]{all}:look[**Keep query history**]{mac win linux}:look[**keep**]{omarchy} | The last 100, 1,000 or 10,000 statements of each connection, on this computer, or Don't keep: every statement run from the SQL editor, a grid's save, a filter or sort you set, and agents' runs, as the [History tab](/sql-editor/#history) shows them. Results are never kept. Don't keep records nothing more, and asks whether to delete what is kept:look[ (Omarchy: `D` deletes, `n` keeps)]{all}:look[ (`D` deletes, `n` keeps)]{omarchy}. **Show History** beside it :look[(Omarchy: Enter)]{all}:look[(:key[Enter])]{omarchy} shows the window's History tab | Last 1,000 |

::::look{mac win linux all}
:::caution
:look[On macOS and Windows the]{mac win all}:look[The]{linux} Editor pane's **Clear history…** deletes the
history of every connection, once you say so; a History tab's own clears
its connection's alone.
:::
::::

A fourth pane, **Keyboard**, lists every command's keys and the scope
each works in, and changes them: a click on a shortcut :look[(Enter in the Omarchy look)]{all}:look[(:key[Enter])]{omarchy}
records new keys, which are saved at once.
[Changing a key](/keyboard-shortcuts/#changing-a-key)
says how, and [The keys](/settings-file/#the-keys) how they are kept.

A fifth pane, **AI assistant**, sets up the assistant: its switch, whose
models it asks, the provider's API key, and the model. It uses your own
account with the provider, and the `[ai]` keys of the
[settings file](/settings-file/) hold what it sets. The key
itself is never in that file: it is kept in the system's keyring:look[ (the Keychain on macOS)]{mac all}.
The key is set up and tested whether the switch is on or off. With the switch
off, the SQL editor has no [Ask](/sql-editor/#ask).

| Option | Choices | Default |
| --- | --- | --- |
| :look[**Use the AI assistant** (Omarchy: ai assistant)]{all}:look[**Use the AI assistant**]{mac win linux}:look[**ai assistant**]{omarchy} | On or off:look[: the switch beside the pane's title]{mac win linux all} | On |
| **Provider** | Anthropic. OpenAI and a local model are listed as coming soon, and cannot be chosen | Anthropic |
| **API key** | :look[Outside the Omarchy look, a field the key is pasted or typed in, shown as dots: Enter saves it in the keyring and tests it, and **Remove** forgets it. In the Omarchy look :key[Enter] on the row opens a line for it, where :key[Enter] saves and tests it and :key[Esc] leaves it, and `x` forgets the kept key.]{all}:look[A field the key is pasted or typed in, shown as dots: :key[Enter] saves it in the keyring and tests it, and **Remove** forgets it.]{mac win linux}:look[:key[Enter] on the row opens a line the key is pasted or typed on, shown as dots: :key[Enter] saves it in the keyring and tests it, :key[Esc] leaves it, and `x` forgets the kept key.]{omarchy} A kept key shows only its last four characters. **Test** :look[(Omarchy: `t`)]{all}:look[(`t`)]{omarchy} asks the provider which models the key may use, and the row says whether it works, or why not. Where `ai.api_key` is `"command"`, the row has no field and says the key is read from a command; Test runs the command | None |
| **Model** | The provider's default, or one of the models the last test listed. Before a test there is the default alone; a model named in the file is listed by its id | Provider default |

A test is one request to `https://api.anthropic.com/v1/models`, which
sends the key and nothing of your databases.

A sixth pane, **Agents & CLI**, sets what programs may do: scripts and
coding agents that use the [command line](/command-line/). It holds what
the `[mcp]` keys hold (their name is from before the command line, and
stays).

- The first group says who serves programs: **Running in this window**,
  **Running in the background service**, or why nothing does and
  [what you can do](/command-line/#its-windows). It says when the last call
  came, and on which connection, and **Show activity** shows the calls. Under
  it you start, stop and [restart](/command-line/#restart-it) the background
  service, which goes on with every window closed, and have it
  [start when you log in](/command-line/#start-at-login). Where the service
  could not [read your approvals](/command-line/#whether-it-can-read-your-approvals),
  a line says so.
- **Command line** shows commands to try. **Test command line** runs
  `tabletist doctor` and says what it found.
- **Coding agents** has **Copy agent instructions**, and the
  [migration guide](/mcp-migration/) for agents set up with MCP.
- **Connections they can use** says how many connections are open to
  programs, and names them, production first, as far as there is room. You
  set each one in Connections. While something that was changed outside
  Tabletist waits for your approval, it is said here, with **Review**.

Where your [administrator's policy](/administrator-policy/) turns
programmatic access off, the pane says so:look[, and has no switch in the macOS, Windows and Linux classic looks. The Omarchy look says it under the switch, which does nothing]{all}:look[, and has no switch]{mac win linux}:look[ under the switch, which does nothing]{omarchy}.
[Agents](/agents/#connect-an-agent) is the guide.

| Option | Choices | Default |
| --- | --- | --- |
| **Allow programmatic access** | On or off. Off ends every session of the command line and of agents | Off |
| **Keep the activity log** | 7, 30, 90 or 365 days | 30 days |
| :look[**Notify when an MCP agent connects** (Omarchy: notify when mcp connects)]{all}:look[**Notify when an MCP agent connects**]{mac win linux}:look[**notify when mcp connects**]{omarchy} | On or off. A command line's session lasts one command, and you are not told of it | On |
| **Keep published queries' values** | On or off. On, the log keeps the values of a published query's run whose caller asked for a reference, encrypted, so that you can [replay it](/agents/#values-of-published-queries) | Off |

The last pane, **Updates**, says whether a newer version is out, and sets
how often Tabletist asks. Its card shows one of: not checked yet; up to date (with when
the last check ran); checking; a version available, with what is new in
it (the first four points of its release notes), its size, **Download
and install**, **Release notes on GitHub** and **Skip this version**;
that a release has no build for this computer yet; that another tool
updates this copy (Homebrew, cargo or your package manager), with the
command to run and **Copy**; or that the check failed, and why. Where
Tabletist cannot replace itself (another tool's copy, a release with no
build for this computer, and Windows, which updates from the release
page), **Release notes on GitHub** takes the place of **Download and
install**. While a version is offered, Updates has a dot in the window's
list of panes:look[ (Omarchy: a `●` after `updates`)]{all}:look[ (a `●` after `updates`)]{omarchy}:look[, and the Omarchy look's status line says `0.4.0 available · :update` for 8 seconds, once a day at most]{omarchy all}.
Nothing opens over your work.

**Download and install** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy} downloads the version offered
beside the app, in a folder of its own (`.tabletist-update-…`, deleted on
a cancel or a failure, and by the next download), and the card shows how
much came and about how long is left, with **Cancel**:look[ (Omarchy: Ctrl+C)]{all}:look[ (:key[Ctrl+C])]{omarchy}.
When the network goes, or is not there as the download starts, the card
says **Waiting for the network** and the download tries again every 2
seconds, and goes on where it stopped once the network is back; after 10
minutes without it, the card says **Couldn't download 0.4.0**, with
**Try again**. A connection that sends nothing for 8 seconds counts as
gone. Before anything is
kept it checks the release's signed `checksums.txt`, then the file's
checksum and that the new version starts; on macOS also that it is
Tabletist, signed by its developer, and approved by Gatekeeper. A file
that fails is deleted and nothing is installed: **The 0.4.0 download
didn't verify** says what failed, with **Download again** and **Report on
GitHub**, which opens a new issue with the versions, the system and the
error filled in (nothing is sent until you submit it there). A download
that never came whole says **Couldn't download 0.4.0**, with **Try
again**.

Once it verified, the card says **0.4.0 is ready to install**, with
**Restart now** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy} and **Later**, which closes Settings and
keeps it ready; on macOS the start screen says `0.4.0 is ready ·
Restart`. It installs only when you choose Restart now: a quit does not
install it, and the next launch offers it again. Restart now first looks
at every window, and the restart waits for what it would interrupt:
unsaved edits in a table, a save running, a table's page, count or
structure being read, a write running in a SQL editor, any other
query an editor runs, and an export or Copy as running, or waiting for
its save dialog. With any of them, the card says **Finish your
work first** and lists them (`Bookshop · dev: 3 unsaved edits in
book_covers`, `Bookshop · dev: query running for 1 min 12 s`,
`Bookshop · dev: exporting reviews.csv`), with
**Restart when done**:look[ (Omarchy: `U`)]{all}:look[ (`U`)]{omarchy}, which restarts as soon as the list
is empty and no other dialog is open, and **Show them**, which closes Settings and
brings the first window with work forward, on its tab. Nothing is
dropped to restart. Once Restart when done is chosen, the card says
`Tabletist restarts once this is done:`, and **Don't restart**
:look[(Omarchy: `U` again)]{all}:look[(`U` again)]{omarchy} takes it back. Where only another dialog is open, such as About
or quick open, the restart waits for it to close.

While the restart begins, the card says **Installing 0.4.0…**. Tabletist
writes `relaunch.json`, hands the update to its installer, quits, and
the new version takes its place and opens the windows you had, with
their tables, filters and SQL editors, whatever **On launch** and
**Restore tabs and filters** say. The installer waits a minute for
Tabletist to quit.
Work you open in the seconds before it is ready is waited for as above
for the first 50 seconds of that minute; work that ends later, or Restart
now chosen later, gives **Couldn't install 0.4.0**, with **Try again**,
since a quit begun then would land after the installer gave up. A quit of
your own inside the minute still installs the update, and `relaunch.json`
is written again as Tabletist quits, so editors opened meanwhile come
back too. The card says Couldn't install too where the installer did not
start. `relaunch.json` is then deleted, as it is by the new version once
read.

:::look{omarchy all}
`:update` in the Omarchy look shows the pane and checks; where it finds a
version Tabletist can install, the footer asks `install 0.4.0 and
restart? [y] yes [N] no`. `y` downloads it and restarts once it is ready,
with the same look for work first; `n`, `N` or :key[Esc] leaves it offered.
:::

| Option | Choices | Default |
| --- | --- | --- |
| **Check for updates** | Every day, Every week or Only when I ask. A check runs at launch when the last one that worked is older than that, then again at that interval while Tabletist is open, and waits for a running query to end. **Check now** under it :look[(Omarchy: `c`)]{all}:look[(`c`)]{omarchy} checks whatever it says:look[, and so do **Tabletist › Check for Updates…** on macOS, **Help › Check for Updates…** on Windows and `:update` in the Omarchy look]{all}:look[, and so does **Tabletist › Check for Updates…**]{mac}:look[, and so does **Help › Check for Updates…**]{win}:look[, and so does `:update`]{omarchy} | Every day |

Tabletist checks
`https://api.github.com/repos/tabletist/tabletist/releases/latest`.
If GitHub returns 404, Tabletist checks the original address,
`https://api.github.com/repos/igor-alexandrov/tabletist/releases/latest`.
Each request sends a user agent with the version, system and processor
(`Tabletist/0.3.0 (macOS 15.1; arm64)`, `Tabletist/0.3.0 (Linux; x86_64)`)
and nothing else. It sends no cookies, IDs or database details. The whole
check takes up to 10 seconds. If a scheduled check fails, Tabletist tries
again after the selected interval. Drafts and pre-releases are
never offered. **Skip this version** :look[(Omarchy: `S`)]{all}:look[(`S`)]{omarchy} sets `updates.skip`:
that version is not offered by a scheduled check, and a newer one is. A
check you ask for offers it anyway.

:look[On macOS and Windows the window shows where the settings file is, and can reveal it in your file manager, export it, or reset the options of the pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents & CLI pane, a reset leaves the server's switch as it is.]{mac win all}:look[The window shows where the settings file is, and can reveal it in your file manager, export it, or reset the options of the pane it shows (on the Editor pane, every key of the `[editor.…]` tables). On the Agents & CLI pane, a reset leaves the server's switch as it is.]{linux}
:look[In the Omarchy look the file is shown beside the options.]{omarchy all}

::::look{all}
<a class="shot" href="/assets/images/omarchy-settings.webp"><img src="/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look, with settings.toml beside the options" width="2880" height="1800" loading="lazy"></a>
::::
