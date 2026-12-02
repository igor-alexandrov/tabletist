---
title: The Omarchy look
description: How Tabletist looks and works on Linux, the keys of the Omarchy look, how it follows the Omarchy theme, and how to use your own colors.
---

On Linux, Tabletist takes the Omarchy look: square corners, the keyboard
first, vim keys, and the desktop's monospace font throughout. Every Linux
desktop gets it until you choose otherwise. On macOS and Windows the app
starts in its classic look. **Settings › Appearance › Interface** switches
between the two at once, on every system: on Linux the classic look is the
macOS one with its keys written with Ctrl, as Windows writes them. In this
look the setting is the `interface` row, first in `appearance`.

<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Tabletist in its Omarchy look: a table filtered with a WHERE line, a row open beside it, and key hints along the bottom" width="2880" height="1800" loading="lazy"></a>

## The keyboard

This page lists the keys of the Omarchy look, grouped by where they
work. The status line along the bottom shows the ones that work where you
are: the keys of the part that has the keyboard (the sidebar, its filter,
the rows, the row panel, a SQL editor's script or its results), with
`ctrl+h/l panes` wherever Ctrl+H and Ctrl+L move to another part. The app's own list (`?`) is shorter: it leaves out the keys of the
dialogs and of the lists that open in an editor.

A letter does its job when no text field has the keyboard. While a field
has it, letters are typed into the field, and Esc gives the keyboard
back. With vim keybindings (the look's own), the SQL editor has vim's
modes besides: there Esc goes from insert mode to normal mode, and a
second Esc gives the keyboard back.

### Everywhere

| Keys | Do |
| --- | --- |
| Ctrl+Shift+C | Open the connection picker. While you type in a field it copies what is selected instead |
| Ctrl+Shift+1 to 9, Ctrl+Tab, Ctrl+Shift+Tab | Switch connection |
| Ctrl+Shift+W | Close the connection |
| Ctrl+T | New SQL editor |
| Ctrl+Shift+D | Switch database, where the server has another. In its menu Ctrl+Enter opens the database in a new window instead |
| Alt+1 to 9 | Go to that tab |
| Ctrl+Shift+[ and ] | Previous and next tab |
| Ctrl+W | Close the tab. While you type in a field it deletes a word instead; in the SQL editor's normal mode it does neither |
| Ctrl+B | Show or hide the sidebar |
| Ctrl+H, Ctrl+L | Move between the parts of the window |
| Ctrl+K, Ctrl+J | In a SQL editor: up to the script, down to its results |
| F6, Shift+F6 | Next and previous part of the window |
| Ctrl+, | Settings |
| Ctrl+=, Ctrl+-, Ctrl+0 | Larger and smaller text, or back to 13: the whole window, under a dialog too |
| `:agents` | Show the Agents tab |
| `:agents log` | Show the Agents tab's log |
| `:history` | Show the [History tab](/tabletist/sql-editor/#history) |
| `:history clear` | Clear this connection's history, once you answer `y` |
| `:keys default` | Open every key in force in your editor, as `settings.toml` spells them, commented: a file to copy lines from, written again each time and never read |
| `:keys cheatsheet` | Save the keys in force as a Markdown cheat sheet, where you say |
| `:set calendar`, `:set nocalendar` | Show or hide the [calendar](/tabletist/editing-data/#the-calendar) under a date's editor, saved as its switch in Settings is |
| `:update` | Show Settings › Updates, and check for a newer version there. Where Tabletist can install it, the footer asks `install <version> and restart?`: `y` downloads it and, once it is ready, restarts as Restart now does: with work open, the block lists the work, and `U` restarts when it is done; `n`, `N` or Esc does not |
| `?` | The list of keys. Type to filter it by name, group or keys (`ctrl+r`), or press keys with Ctrl or Alt held to list the commands they are keys of. Esc clears the filter, then closes |

Ctrl+P opens quick open from any pane: a picker at the top of the
window that finds a table or view by name, in this connection or (Tab)
in every open one. With nothing typed it lists what you opened lately,
numbered; once you type, it lists what matches. Its commands stay on `:`.
`/` in the sidebar still filters the sidebar's list.

| Keys | Do |
| --- | --- |
| `Ctrl+P` | Open it |
| `Ctrl+N`, `Ctrl+P`, Down, Up | Move in the list |
| `Enter` | Open the one picked, or show its tab where it has one |
| `1` to `9` | With nothing typed: open that recent. Once you type, digits are typed |
| `Tab` | Search every open connection, or this one again |
| `Ctrl+E` | [Export](/tabletist/browsing-data/#exporting) the table or view picked: it opens, with the export's float over it |
| `Esc` | Close |

### The picker

| Keys | Do |
| --- | --- |
| `j` `k`, arrows | Move |
| Enter | Connect, or show the connection if it is open already |
| Shift+Enter | Open one more window of it |
| `n` | New connection |
| `e` | Edit |
| `yy` then `p` | Duplicate |
| `dd` | Delete, once you say so: `y` deletes it, `n` or Esc keeps it |
| `/` | Filter the list |
| `m` | Move the connection to a group: `j` `k`, Enter to pick one, Esc. **new group…** asks for its name in the status line |
| `R` | Rename the connection's group in the status line: Enter renames, Esc keeps. A connection with no group of its own says so |
| `g` | Head the list by group or by environment |
| `a` | What agents may do on the connection: `j` `k`, Enter to set it, `t` for its Agents tab, Esc |
| Esc | Cancel connecting |

<a class="shot" href="/tabletist/assets/images/omarchy-connections.webp"><img src="/tabletist/assets/images/omarchy-connections.webp" alt="The connection picker in the Omarchy look, with its keys along the bottom" width="2560" height="1600" loading="lazy"></a>

### The connection form

| Keys | Do |
| --- | --- |
| Tab | Next field |
| `u` | Paste a URL |
| Ctrl+T | Test |
| Ctrl+S | Save |
| Ctrl+Enter | Save and connect |
| Backspace, Delete | In the empty password field: forget the saved password |
| Up, Down | In add table…'s or add column…'s list: move. Enter adds the one chosen, or in add column…'s puts a table chosen in the field for its columns, and Esc closes the field. In a Files connection's list of files: move. On a row of its join with saved connections: move to the row above or below |
| Enter, Space | Choose the choice the cursor is on: a type, an environment, folder or files. On a closed section's heading (a Files connection's reading csv, join with saved connections or agents): open it, and on an open one, close it. On a row of join with saved connections: attach that connection, or let it go. On group: open its list of groups, where Up and Down move and Enter picks; new group… turns it into a field for a new group's name |
| Ctrl+O | A Files connection: pick its folder, or add files to its list, in the file chooser |
| Ctrl+N, Ctrl+P | A Files connection's folder, or the add line under its list of files, while the names a typed path starts are listed under it: move (Down and Up too). Enter takes one: a folder lists its own names, a file is added to the list. Esc closes the list. In the add line with nothing listed, Enter adds the path as typed, if it names a file from `/` or `~` |
| `a` | A Files connection's list: add files |
| `x` | A Files connection's list: take the file under the cursor off the list. The file stays on disk |
| `R` | A Files connection's reading csv: take the override the cursor is on off. Other overrides still apply |
| `t`, `e`, `s` | A Files connection's partial Test: read the column of the value that could not be read as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the Test runs again |
| Esc | Cancel. In new group…'s field: back to the list of groups |

<a class="shot" href="/tabletist/assets/images/omarchy-connection-edit.webp"><img src="/tabletist/assets/images/omarchy-connection-edit.webp" alt="The connection form in the Omarchy look, for a production database behind an SSH tunnel" width="2200" height="2032" loading="lazy"></a>

### The sidebar

| Keys | Do |
| --- | --- |
| `j` `k`, arrows, Home, End | Move |
| Enter | Open the table or view, or fold or open a group |
| `za` | Fold or open the group under the cursor; on a table of a group, fold its group |
| `zM` `zR` | Fold every group, open every group |
| `/` | Filter the list |
| Enter, Esc | In the filter: back to the list |
| `t` | Switch between tree and flat. The connection keeps its choice; Settings › Appearance sets the default |
| `R` | Reload the list |
| `ga` | Show the Agents tab |
| `E` | [Export](/tabletist/browsing-data/#exporting) the table under the cursor: it opens, with the export's float over it |
| Right-click | A table's or view's menu: open, structure, ddl, copy name, export… |
| Ctrl+B | Hide the sidebar |

A group's tables are drawn two cells in, with a `│` before them and
without the group's prefix. The status line names the table under the
cursor in full: `book_covers · table · 13 rows`.

### The start screen

A window with no tab open shows the start screen in the main pane: the
connection in one line (a production connection gets its red strip there,
with `read-only` where it is), the five tables, views and SQL editors you
opened last on this connection, numbered, and under `start` the ways to
begin. On your first visit it lists the largest tables instead, from the
database's statistics, so nothing is queried (a SQLite file lists its
tables by name). A `/` line under the connection holds the search. The
status line says `-- START --` while no tab is open. After a connect the
keyboard is in the sidebar; Ctrl+L gives it to the screen, whose border
lights, and Ctrl+H puts it back.

| Keys | Do |
| --- | --- |
| `1` to `9` | Open that row |
| `/` | Search the tables and views; type to filter |
| `t` | New SQL editor |
| `d` | Switch database, where the server has another |
| `e` | Edit the connection |
| `a` | Show the Agents tab |

With the search open, the matches replace the start lists:

| Keys | Do |
| --- | --- |
| `Ctrl+N`, `Ctrl+P` | Move down and up the matches |
| `Enter` | Open the one picked |
| `Esc` | Clear the search and go back |

### A table

| Keys | Do |
| --- | --- |
| `j` `k` | Move by row |
| `h` `l` | Move by column |
| Arrows, Page Up, Page Down, Home, End | Move in the grid |
| Ctrl+Alt+Left and Right | Previous and next page |
| `/` | Filter with a WHERE line |
| Ctrl+F | Filter bar |
| `gd` | Follow the selected foreign key. On a row whose delete a foreign key refused, open the rows that hold it |
| `ga` | Show the Agents tab |
| `v` then `y` | Copy the cell |
| `R` | Reload |
| Ctrl+C | Cancel the running query |
| `r`, `s`, `S` | Show the rows, the structure or the DDL, from any of them |
| `t`, `e`, `x` | A Files table whose file could not be read, while its banner shows: read the column of the value as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the connection opens again with it; skipping closes the table. `s` still shows the structure |
| `:ddl` | The DDL view of the table under the sidebar's cursor (with the keyboard in the sidebar), or else of the table in front |
| `E`, `:export` | [Export](/tabletist/browsing-data/#exporting) the table: the float. With a selection it starts on the selected rows, and a block on its columns. Tab moves, Space or Enter chooses, Enter on the save to line exports, Ctrl+R shows the SQL it runs, Esc closes. On the save to line, the names of its folder that start with what you typed are listed: Ctrl+N and Ctrl+P move, Enter takes one, Esc closes the list. Ctrl+O picks the file in the desktop's save dialog. In its column list Space includes, `K` and `J` move, `a` takes all and `n` none. After a failure `:export` does what its line offers: tries again, shows the SQL after a timeout, the float for another name, or the float on a file when the clipboard could not take the rows. A right-click on the rows offers export selection… too |
| `:export json` | The float, in that format: `csv`, `tsv`, `json`, `jsonl`, `sql` or `md` |
| `:w ~/Downloads/reviews.csv` | Export the table now, in the format of the ending, with its filter and sort. A name without a folder goes to your downloads folder. `:w!` replaces a file that is there |
| `:export cancel` | Stop the running export: nothing is saved. With two or more running, a list of them: a digit, or Ctrl+N and Ctrl+P then Enter, cancels the one picked, Esc closes it |
| `go` | While the status line says an export is done: open its folder (of the one it names, with several) |
| Esc | While the status line says an export failed: put it away (the one it names) |

`V` then `y` copies whole rows, with tabs between the values.

### The Agents tab

| Keys | Do |
| --- | --- |
| `y` | Copy the command that connects an agent |
| `o` | Turn the agent server on, while it is off |
| `s` | Settings › Agents, while the server is off or no agent is here |
| `e` | Allow agents on this connection, while their access is off |
| `j` / `k` | Move among the agents' sessions: those here, then those elsewhere |
| `S` | Stop the selected session, wherever it works |
| `X` | Stop every agent here, and turn this connection's access off |
| Enter | Show the window of the connection the selected agent works on |
| `l` | Show the log of agents' calls, and back |
| `L` | In the log, every connection's calls, or this one's |
| `/` | In the log, open its filters: the search, the agent and the result. Tab moves among them, Enter or Space picks |
| Enter | In the log, show the selected call's details, and close them |
| `o` | In the log, open the selected call's statement in a SQL editor, read-only and not run |
| `E` | In the log, export the calls that pass its filters, as CSV or JSON Lines |
| Esc | Close the log's filters, and keep them, or the call's details |
| `j` / `k` | In the log, move among the calls |

### The Structure view

Ctrl+L brings the keyboard to its columns, as it does to the rows.

| Keys | Do |
| --- | --- |
| `j` `k`, Up, Down | Move by column |
| `gl` | Use the column under the cursor as the label for foreign keys |
| `:label` | Choose that label from a list. In it, `j` `k` move, Enter chooses and Esc closes |
| `:label auto` | Back to the app's own pick |
| `:label none` | No label: rows are listed by their keys alone |
| `:label` and a column's name | Use that column |

The label is the column that the table's rows are read by in the list of a
foreign key that points at it:
[Editing data](/tabletist/editing-data/#the-label-column) says
what it does. A key or a column of bytes is not taken, and the status line
says why.

### The DDL view

`S` (or `ddl` in a table's header) shows its definition as text, as
[Browsing data](/tabletist/browsing-data/#ddl) says: read-only,
with line numbers. The header says where it comes from and from which
server, and the outline beside the text lists its parts with how much each
holds, the part the cursor is in marked. Click a part to go to it.

| Keys | Do |
| --- | --- |
| `j` `k`, Up, Down | Move by line |
| `gg` `G` | The first line and the last |
| `]]` `[[` | The next part and the one before |
| `V` | Select whole lines from the cursor's, or end the selection |
| `y` | Copy the selected lines, or all of the text with none selected |
| `e` | Open the text in a new SQL editor, which runs nothing |
| Esc | End the selection (with none, Esc does what it does elsewhere: it closes Review SQL) |
| `R` | Read it again; after an error, try again |

The status line says how many lines are selected and which line the
cursor is on.

### The row panel

| Keys | Do |
| --- | --- |
| Enter | Open the row panel, with the keyboard on its fields. Ctrl+L goes to it too |
| Ctrl+Shift+R | Show or hide the row panel |
| `j` `k`, Up, Down | Move between its fields |
| Enter, `i` | Edit the field |
| `[` `]` | Previous and next row, while the panel shows. Where there is an error to go to, the bracket waits for the key after it: `e` goes to the error, and any other key steps the row. A key that moves then moves on from there; a key that edits, and `:`, are dropped, so the edit never lands on the row you left: press it again |
| `za` | Fold the documents in it |
| `l` | On a JSON field, go into its tree: there `j` `k` move by line, `gg` `G` go to the first and last, `h` `l` fold or go up and in, `za` folds the line's node, `yy` copies the line's value and `yp` its path, and Esc goes back to the field |
| `cc`, `x`, `D`, `u` | Work on the field as they do on its cell |
| `E` | [Export](/tabletist/browsing-data/#exporting) the panel's row alone: the float |
| Ctrl+H | Back to the grid, on that field's cell |
| Esc | From its fields, back to the rows. From the rows, close it |

### Editing

| Keys | Do |
| --- | --- |
| `i` | Edit the cell |
| `cc` | Edit the cell from nothing |
| `o`, `O` | Add a row below the cursor's row, or above it |
| `yy` | Yank the cursor's row, and put it on the clipboard |
| `p`, `P` | Put a copy of the yanked row below the cursor's row, or above it |
| `dd` | Delete the row: mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
| `3dd` | The same for the cursor's row and the two after it. Any count works, up to 1,000 rows. The cursor moves to the row after them |
| `v`, Ctrl+V | Start a selection of cells, or a block, on the cursor's cell. The moves stretch it. The status line reads `-- VISUAL --` or `-- VISUAL BLOCK --` and its size |
| `V` | Start a selection of rows on the cursor's row. `j`, `k` and the other moves extend it. The status line reads `-- VISUAL LINE --` and counts its rows |
| `y` | In a selection: copy it, with tabs between the values, and leave it |
| `gy` | [Copy as](/tabletist/browsing-data/#copying): the selection, or the cursor's row, in a format. One letter picks: `c` csv, `t` tsv, `j` json, `m` markdown, `s` sql insert, `n` column names. Ctrl+N and Ctrl+P move, Enter picks, Esc closes. In the row panel it copies the row, but not a new one. A selection past the clipboard's limit copies nothing: the line ends `E export`, the selection stays, and `E` opens the float on it in that format, to a file |
| `d` | In a selection of rows: delete its rows, or restore them where all are marked. New rows among them are dropped |
| Esc, or the key that started it | Leave the selection |
| Enter, Tab, Shift+Tab | Keep the edit and move down, right or left |
| Esc | Leave the editor and keep the edit |
| Ctrl+C | Drop the edit |
| Ctrl+N, Ctrl+P, Down, Up, Page Down, Page Up | Move in a foreign key cell's list |
| Enter, Tab | In that list: set the cell to the highlighted row |
| Esc | In that list: close it and leave the cell as it was |
| Ctrl+L | In that list: choose the column that labels it. In the chooser, `j` `k`, Ctrl+N, Ctrl+P and the arrows move, Enter chooses and Esc closes |
| Alt+Enter | Open the large editor. In it, Ctrl+Enter applies, Esc keeps the text, Ctrl+C drops it and Ctrl+Shift+F formats JSON |
| `x` | Set NULL. On a column that cannot be NULL, the status line says so |
| `D` | Set DEFAULT, where the column has a default |
| Space | Flip a boolean cell: true, false, NULL |
| `u` | Revert the cell |
| `:w`, Ctrl+S | Save all pending changes |
| `:e!` | Discard all pending changes |
| `:diff` | Show the SQL of the pending changes |
| `Y` | Copy that SQL, while it shows |
| `]e`, `[e` | Next and previous error: a cell to fix, or a row a save failed on. Past the last it starts again at the first |
| Esc | Close that SQL |

A date or time cell has no key for the time of the save: type `now()`
into it.

The `:` prompt takes `w`, `e!` and `diff` on a table, the `label` lines in
its Structure view, `ddl` from any pane, `ro` and `rw` in a SQL editor, and
nothing else.

<a class="shot" href="/tabletist/assets/images/omarchy-edit-review.webp"><img src="/tabletist/assets/images/omarchy-edit-review.webp" alt="The :diff panel above the status line, showing the statement a save will run" width="2560" height="1600" loading="lazy"></a>

A save can ask you something first. Each question has its own keys:

| Question | Keys |
| --- | --- |
| A save to production | Type the database's name, then Enter. Where the connection names no database, its own name. Esc goes back |
| A row that changed on the server | `o` overwrite, `s` use the server's values, `k` or Esc keep mine and reload. PgUp and PgDn scroll |
| A row that was deleted on the server | `d` discard my changes, `k` or Esc keep them pending |
| Leaving with pending changes | `w` write, `d` discard, Esc stay |

<a class="shot" href="/tabletist/assets/images/omarchy-edit-conflict.webp"><img src="/tabletist/assets/images/omarchy-edit-conflict.webp" alt="The conflict box in the Omarchy look, with a letter for each answer" width="2560" height="1600" loading="lazy"></a>

### The SQL editor

| Keys | Do |
| --- | --- |
| Ctrl+Enter | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
| Ctrl+Shift+Enter | Run all |
| Ctrl+C | Cancel the run, while one runs. With none running it copies |
| Esc, Ctrl+[ | In insert mode, normal mode. In normal mode, leave the editor: the letters below are read from then on |
| Ctrl+R | In normal mode: redo |
| vim's keys | In normal and visual mode: moves, `d` `c` `y`, `p`, `u` and Ctrl+R, `v` and `V`, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them |
| Ctrl+J | Give the keyboard to the results. Ctrl+K gives it back to the script |
| `]e`, `[e` | Put the cursor where the last run's error is, while the script is the one that ran |
| `=` | Format, with the keyboard out of the text. In normal mode, `==` formats the statement at the cursor and `gg=G` all of it |
| Tab, Shift+Tab | Indent, outdent, in the text: at the cursor, or every line of the selection |
| `:ro`, `:rw` | Read-only and read-write runs, from normal mode or with the keyboard out of the text |
| `:w` | Nothing: vim's write, where the editor has nothing to write, and never writes to the database |
| `:export`, `:export json` | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result): the float, in a format if you name one |
| `:w ~/Downloads/query-1.csv` | Export the result's loaded rows now, in the format of the ending. `:w!` replaces a file that is there |
| Ctrl+Space | Complete |
| `y`; `n`, Enter or Esc | When the status line asks before a run that changes every row of a table (an `UPDATE` or a `DELETE` without `WHERE`, a `TRUNCATE`): run it; do not |

<a class="shot" href="/tabletist/assets/images/omarchy-sql.webp"><img src="/tabletist/assets/images/omarchy-sql.webp" alt="A SQL editor in the Omarchy look, with its result under it and the run keys in the status line" width="2560" height="1600" loading="lazy"></a>

While the completion list is open:

| Keys | Do |
| --- | --- |
| Up, Down, Ctrl+P, Ctrl+N | Move in the list |
| Tab | Accept |
| Enter | Accept, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
| Esc | Close the list |

On a result, with the keyboard out of the editor:

| Keys | Do |
| --- | --- |
| `j` `k`, `h` `l` | Move in the result |
| `v`, Ctrl+V, `V` | Select cells, a block, or whole rows, as in a table. `y` copies the selection and Esc leaves it |
| `gy` | [Copy as](/tabletist/browsing-data/#copying): the selection in a format |
| `E` | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result): the float. With a selection it starts on the selected rows. In it, run again without the limit is offered where `a` (show all) is |
| Enter | Show the selected row in the row panel |
| Ctrl+Shift+R | Show or hide the row panel |
| `[` `]` | Previous and next row, while the panel shows |

When a read-only run refused a write, the card in Messages has its own
letters: `e` edits the connection, and `w` allows writes in this tab or
runs the statements again in a read-write transaction, whichever the card
offers.

Under a result the limit cut, `a` shows all of it. When the timeout
stopped a run, `t` runs it again without one. Times read "45s", "1m" and
"1m 30s" in this look.

### The History tab

| Keys | Do |
| --- | --- |
| `j` `k`, arrows | Move among the statements |
| `r` | Run the selected read again, in a new SQL tab. On a write the status line says that writes open with Enter |
| Enter | Open the selected statement in a SQL tab, a write's in a read-only one |
| `a` | On an agent's statement: open its call in the Agents tab's log |
| `f` | On a filter's: open its table with that filter and sort |
| `y` | Copy the selected statement |
| `/` | The filter line: plain words search the SQL; `source:sql`, `source:save`, `source:filter`, `source:agent`, `source:export`, `result:ok`, `result:error`, `result:cancelled` and `result:saved` choose. A token it does not know shows in red and is left out. Esc closes the line and keeps it |
| `y`, `n` or Esc | Clear the history, or keep it, when `:history clear` asks |

### Settings

| Keys | Do |
| --- | --- |
| `j` `k` | Move |
| `h` `l` | Change the option. On the language row: System, English, Português (Brasil), then Русский; System is there only where Tabletist has a translation of the system's language, and `R` puts it back either way |
| Space | Toggle the option |
| Ctrl+H, Ctrl+L | The pane before or after: General, Appearance, Editor, Keyboard, Agents, Updates |
| Enter | On the Agents pane: show the Agents tab, Connections or the log, from the status, access or log row. On the Editor pane's keep row: show the History tab |
| `y` | On the Agents pane: copy the command that connects Claude Code. On the Updates pane, where your package manager, Homebrew or cargo updates Tabletist: copy its command |
| `c` | On the Updates pane: check for a newer version now |
| `n` | On the Updates pane, while a version is offered: its release notes in `$PAGER` (`less` without one), in a terminal; where none can be started, its page in the browser |
| `S` | On the Updates pane: skip the version offered |
| `U` | On the Updates pane: download and install the version offered; once it is ready, restart into it; with work open, restart when it is done, or, pressed again, don't; after a download or an install that failed, download it again |
| Ctrl+C | On the Updates pane: cancel the download |
| Ctrl+E | Open `settings.toml` in your editor |
| `R` | Reset the option. The agent server's switch is left as it is |
| `D`, `n` | On the Editor pane, once keep is set to don't keep: delete the history kept, or keep it |
| Esc | Close |

### Settings › Keyboard

The Keyboard pane lists the commands by group, each with the scope its
keys work in and the keys, and changes them: the defaults are the ones on
this page. A command marked `not built yet` has its keys kept for it, and
they do nothing until it is built; `:keys default` marks its lines so.

| Keys | Do |
| --- | --- |
| `j` `k` | Move |
| `h` `l` | The group before or after |
| Enter | Record new keys for the command |
| `dd` | Unbind it: none of its keys does anything |
| `R` | Put its keys back |
| `/` | Filter the commands by name, group or keys typed (`ctrl+r`). Enter or Esc gives the keys back to the list |
| `?` | Then press keys: list the commands they are keys of. Esc lists them all again |
| Ctrl+E | Open `settings.toml` in your editor |
| Esc | Close |

While a command records, `press keys…` stands in its keys. A chord is
taken at once. Letters gather into keys of several (`gd`), which end 800
ms after the last letter or on Enter, and a line of the prompt (`:w`)
ends on Enter; Backspace takes a letter back and Esc gives up. A command
takes keys of the kind it has: Delete row typed letters, Toggle sidebar a
chord, Save changes a line or a chord, and new keys of one kind leave its
keys of the other. Super is never bound (Hyprland owns it), nor are `:`
alone and Esc, nor vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`,
`ctrl+r`) in an editor, nor letters that start with a digit, which is a
count. Keys another command has offer `[s] swap` where the exchange can
stand: that command gives up the keys and gets the ones this one had. The file beside the list shows the keys' part of
`settings.toml` as it is.

The Mac's keys are in [Tabletist on macOS](/tabletist/macos/#the-keyboard),
and the keys of the macOS and Windows looks together in
[Keyboard shortcuts](/tabletist/keyboard-shortcuts/).

## Themes

On Omarchy, Tabletist follows the current theme and recolors when you
switch themes, while it runs. On another Linux desktop it follows the
system's light or dark setting.

Tabletist maps an Omarchy theme onto its own palette with a template. The
one it ships is
[`contrib/omarchy/tabletist.json.tpl`](https://github.com/igor-alexandrov/tabletist/blob/main/contrib/omarchy/tabletist.json.tpl)
in the source; a `tabletist.json.tpl` of your own in
`~/.config/omarchy/themed` is used instead.

### Pinning a theme

**Settings › Appearance** shows the theme drawn now and the palette it
gave. `l` on the theme row pins the theme Omarchy shows: Tabletist keeps
it when you switch Omarchy's theme, and `h` follows Omarchy again.

A theme can also be pinned in `settings.toml`, by the name of an Omarchy
theme, yours or one Omarchy ships:

```toml
[appearance]
theme = "Tokyo Night"
```

### Your own colors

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

## Settings

Cmd/Ctrl+, opens Settings. In the Omarchy look it is a full screen with
`settings.toml` shown beside the options. Edits made to the file in your
editor are applied while Tabletist runs.

### The font and its size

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
and so do Ctrl+= and Ctrl+- anywhere in the window, which the status line
says for 4 seconds; Ctrl+0, or `R` on the row, puts back 13.

<a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look: the options on the left and settings.toml on the right" width="2880" height="1800" loading="lazy"></a>
