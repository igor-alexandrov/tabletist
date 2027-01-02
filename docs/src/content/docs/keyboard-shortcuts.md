---
title: Keyboard shortcuts
description: The keys of each look, macOS, Windows, Linux's classic look and the Omarchy look, grouped by where they work.
---

::::look{mac win linux all}
Press :key[?] in the app for a shorter version of this list, with the keys of
the look you are using. It leaves out the keys of the dialogs and of the
lists that open in an editor, which are here. Type in its search field
to find a command by its name, its group or its keys (`ctrl+r`, `cmd r`,
`⌘R`), or press keys in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win linux} held to list the commands
they are keys of. :key[Esc] clears the search, and closes the list once it is
clear.

:look[The menu bar:look[ on macOS and Windows]{all} shows the keys of this page, and your own from **Settings › Keyboard**.]{mac win all}

A button with a key says it in its tooltip, dimmed after its name: the
key that does the same in the pane the button is in. The tree's reload
button says :look[**Reload ⌘R** on macOS and **Reload Ctrl+R** on Windows]{all}:look[**Reload ⌘R**]{mac}:look[**Reload Ctrl+R**]{win linux}:
that key reloads the tree while the tree has the keyboard, and the rows
while a table has it. A tab's close button names :key[Mod+W] on the tab in
front only, the one that key closes.

:::look{all}
In this page, **Mod** is Cmd on macOS and Ctrl on Windows and Linux. Keys
written with Ctrl are Ctrl on every system.
:::

The left end of the status bar names the part of the window that takes a
shortcut now: Tables, Data, Structure, DDL, SQL editor, Results, Row panel,
Agents or Start. It says the same after a click, :key[F6] or a key, and shows
nothing while a dialog is open.
:look[The Omarchy look names that part's keys on its status line instead.]{all}
::::

## Changing a key

:::look{omarchy}
**Settings › Keyboard** changes the keys in the Omarchy look too, with
keys of its own: [Settings › Keyboard](/keyboard-shortcuts/#settings--keyboard)
in the Omarchy look's keys lists them.
:::

::::look{mac win linux all}
Every key in this page is a default. **Settings › Keyboard** lists the
commands with their keys and the scope each key works in: the same keys
can do different things in different scopes (:key[Mod+N] is New connection in
the picker and Add row on a table), and a key of the whole window counts
in every scope. Click a shortcut and press the new keys: they are saved at
once, and every list, hint and tooltip names them from then on. A key
needs :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win linux} with it, or is a function key (:key[F1] to :key[F19]).

A key the system keeps, or one Tabletist keeps for itself (the keys that
move, :key[Mod+1] to :key[9]), is refused, and so is one another command has in the
same scope or in the whole window: for that one the pane offers **Swap**,
an exchange that gives the other command the keys yours had in that key's
place, where both can stand. :key[Esc] gives up, and :key[Backspace] leaves the
command with no key. A changed row has a dot before its keys and, under
the pointer, a button that puts its defaults back (a default another
command has been given since stays that command's); **Reset all…** puts
every key back. The search field finds a command by
its name or its group, or by its keys when you type them (`ctrl+r`) or
press them in it with :look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}:look[:key[Ctrl] or :key[Alt]]{win linux} held, and **Changed** lists the keys you changed. **Export cheat sheet**
saves the keys in force as a Markdown file.

A few commands are not built yet, among them Commit:
the pane lists them with the keys they will have, marked **Not built
yet**, and those keys do nothing until the command is built. You can
still change them. The cheat sheet marks them too.

Some keys cannot be changed: they are dimmed. The keys you change are kept
in `settings.toml`, in
[tables of their own](/settings-file/#the-keys).
::::

::::look{mac win linux all}

## Connections

| Keys | Do |
| --- | --- |
| Mod+O | Open the connection picker |
| Mod+1 to 9, Ctrl+Tab, Ctrl+Shift+Tab | Switch connection |
| Mod+Shift+W | Close the connection |
| Esc | Cancel connecting |

In the picker:

| Keys | Do |
| --- | --- |
| Arrows, Enter | Pick a connection. :key[Mod+Up] and :key[Mod+Down] go to the first and the last |
| Shift+Enter | Open one more window of it |
| Mod+N | New connection |
| Mod+Shift+I | Import connections from another app's file |
| Mod+E | Edit |
| Mod+D | Duplicate |
| Mod+Backspace | Delete, once you say so. :key[Esc] keeps the connection |

In the menu of the server's databases:

| Keys | Do |
| --- | --- |
| Arrows, then Enter | Switch this window to the database |
| Mod+Enter | Open the database in a new window |

In the connection dialog:

| Keys | Do |
| --- | --- |
| Mod+S | Save |
| Mod+T | Test |
| Mod+Enter | Save and connect |
| Backspace, Delete | In the empty Password field: forget the saved password |
| Up, Down | In Add table…'s or Add column…'s list: move. :key[Enter] adds the one chosen, or in Add column…'s puts a table chosen in the field for its columns, and :key[Esc] closes the field |
| Esc | Cancel |

In the [1Password picker](/connections/#choose-the-password):

| Keys | Do |
| --- | --- |
| Up, Down | Move the highlight; the search keeps the keyboard |
| Enter | Open the highlighted account, vault or item, or put the highlighted field in the form |
| Mod+[ | Back to the list before |
| Esc | Close the lists. The form stays open |

## The window

| Keys | Do |
| --- | --- |
| Mod+P | Quick open:look[ (Ctrl+P in the Omarchy look too)]{all}. In it, :key[Up] and :key[Down] move, :key[Enter] opens, :key[Tab] searches every open connection and :key[Esc] closes. :look[On macOS and Windows, ]{all}:key[Alt+Enter] opens a SQL editor reading the rows, and `>` typed first lists the commands alone (and, with a word after it, the settings). :key[Mod+Shift+E] ([Export](/browsing-data/#exporting):look[, Ctrl+E in the Omarchy look]{all}) opens the table or view picked, with the export over it |
| Mod+Shift+' | Move the keyboard to the newest [export's toast](/browsing-data/#exporting). :key[Tab] and :key[Shift+Tab] go round every toast's buttons, :key[Esc] gives the keyboard back.:look[ The Omarchy look has no such key: its status line has no buttons]{all} |
| Mod+B | Show or hide the sidebar |
| Mod+Alt+A | Show the Agents tab |
| Mod+Alt+Shift+A | [Review programmatic access](/agents/#review-programmatic-access) |
| Mod+Alt+Shift+P | Show the [changes programs proposed](/proposed-changes/#review-a-proposal) |
| Space | In a proposed change's review: tick the box, approve or reject, whichever has the keyboard. Enter presses none of them |
| Mod+Y | Show the [History tab](/sql-editor/#history). Not while you type in a text field, where it is redo |
| Mod+W | Close the tab |
| Mod+Shift+T | [Reopen the last closed tab](/sql-editor/#reopen-a-closed-tab), and pressed again the one before it |
| Mod+Shift+[ and ] | Previous and next tab |
| F6, Shift+F6 | Next and previous part of the window |
| Mod+, | Settings |
| Mod+=, Mod+-, Mod+0 | The interface scale a step larger, a step smaller, or back to 100%: the whole window, under a dialog too |
| ? | This list |

With no tab open the window shows the start screen, whose search field
takes what you type (:key[Mod+P] opens the same search from anywhere):

| Keys | Do |
| --- | --- |
| Up, Down | Move among the matches |
| Enter | Open the one picked |
| Alt+Enter | Open it in a new SQL editor |
| Esc | Clear the search |

## Tables

| Keys | Do |
| --- | --- |
| Arrows, Home, End | Move in the sidebar. :key[Right] opens a group, :key[Left] closes it or goes from a table up to its group. :key[Mod+Up] and :key[Mod+Down] go to the top and the bottom, as :key[Home] and :key[End] do |
| Enter | In the sidebar, open the table or view, or fold or open a group |
| Arrows, Page Up, Page Down, Home, End | Move in the grid |
| Mod+Up, Mod+Down | First and last row, as :key[Home] and :key[End] |
| Mod+Left, Mod+Right | First and last column |
| Mod+Alt+Left and Right | Previous and next page |
| Mod+F | Filter bar |
| Mod+Shift+F | [Filter by the cell's value](/browsing-data/#filter-by-a-cells-value) |
| Mod+Alt+F | Filter out the cell's value |
| Mod+R | Reload |
| Mod+. | Cancel the running query |
| Mod+I | Open the row panel, with the keyboard on its fields. :key[Esc] goes back to the rows |
| Mod+Shift+R | Show or hide the row panel |
| Mod+Alt+R | Show [what points at the row](/browsing-data/#what-points-at-a-row) in the row panel. The arrows move in the list, :key[Enter] opens the rows, :key[Esc] goes back |
| Mod+C | Copy the selection, or the cell |
| Mod+Shift+C | Copy the selected rows |
| :key[Ctrl+Cmd+1, 2, 3]{win="Alt+1, 2, 3"} | Show the rows, the structure, the DDL |

On a JSON field of the row panel, Right goes into its tree. There:

| Keys | Do |
| --- | --- |
| Up, Down, Home, End | Move by line, the closing `}` and `]` lines too |
| Right | Open a folded node, or go to an open one's first child |
| Left | Fold an open node, or go up to its parent. On the folded root, back to the field |
| Mod+C | [Copy the line's value](/browsing-data/#the-row-panel) |
| :key[Cmd+Alt+C]{win="Ctrl+Shift+C"} | Copy the line's path |
| Shift+F10 | Open the line's menu |
| Esc | Back to the field |

In a table's [Structure view](/browsing-data/#structure):

| Keys | Do |
| --- | --- |
| Mod+L | Choose the column that labels the table's rows for foreign keys |
| Up, Down | Move by column |
| Mod+Alt+L | Use the column under the cursor as that label |

The last two work with the keyboard on the view's columns: click a
column's line, or come to them with :key[Tab] or :key[F6].

In a table's [DDL view](/browsing-data/#ddl):

| Keys | Do |
| --- | --- |
| Mod+Shift+C | Copy the DDL: the selected text, or all of it |
| Alt+Enter | Open the DDL in a new SQL editor |

In a [Redis](/connections/#redis) window:

| Keys | Do |
| --- | --- |
| Arrows, Home, End | Move in the keys. Right opens a group, Left closes it or goes to its group |
| Enter | Open the key, or open or close the group |
| Mod+F | Filter the keys by a pattern |
| Mod+R | Scan the keys again |
| Mod+Shift+D | Switch database |
| Mod+C | Copy the value's selected cell |

In a [ClickHouse](/connections/#clickhouse) window the keys of tables and the
SQL editor are the same, and this one does more:

| Keys | Do |
| --- | --- |
| Mod+R | Read the table again, or with no tab open the databases and the server |

## Editing

:::look{all}
These are the keys of the macOS and Windows looks and of Linux's classic
look. The Omarchy look has [its own](/keyboard-shortcuts/#editing-in-the-omarchy-look).
:::

| Keys | Do |
| --- | --- |
| Enter, F2 | Edit the cell. Typing on a selected cell starts an edit too, and so does a double-click |
| Mod+N | [Add a row](/editing-data/#add-a-row), at the top of the grid, while a table's rows are in front |
| Down | On the table's last row, on its last page: add a row below it |
| Mod+D | [Duplicate the selected rows](/editing-data/#duplicate-a-row), as new rows at the top of the grid |
| Backspace, Delete | [Delete the row](/editing-data/#delete-a-row): mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
| Shift+arrows | [Select cells](/browsing-data/#selecting) from the selected one. :key[Shift] with a click, or a drag, selects through to the clicked cell. :key[Backspace] then [deletes their rows](/editing-data/#delete-a-row) |
| Click a row's number | Select the row. Shift-click selects through to another, :look[Mod-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux} adds or takes out one |
| Shift+Space | Select the rows of the selected cells |
| Mod+A | Select every row loaded |
| Mod+C, Mod+Shift+C | Copy the selection as tab-separated values, or its rows whole. One cell is copied as it is |
| Mod+Alt+C | [Copy as](/browsing-data/#copying): the selection in CSV (C), TSV (T), JSON (J), Markdown (M), SQL INSERT (S), or its column names (N). :key[Up] and :key[Down] move, :key[Enter] picks, :key[Esc] closes |
| Mod+Shift+E | [Export](/browsing-data/#exporting) the table in front, the one selected in the sidebar, or [a SQL editor's result](/browsing-data/#exporting-a-sql-result); on the row panel, its row alone. In the sheet :key[Enter] exports, :key[Esc] closes, and :key[Alt+Up] and :key[Alt+Down] move a chosen column |
| Enter, Tab, Shift+Tab | Keep the edit and move down, right or left |
| Alt+Enter | Open the large editor. In it, :key[Mod+Enter] applies and :key[Esc] cancels |
| Esc | Cancel the edit |
| Mod+L | In a foreign key cell's list: [choose the column that labels it](/editing-data/#the-label-column). In the chooser, :key[Up] and :key[Down] move, :key[Enter] chooses and :key[Esc] closes |
| Mod+Backspace | Set NULL |
| Mod+' | Set DEFAULT, where the column has a default |
| Space | Flip a boolean cell: true, false, NULL |
| Mod+Z | Revert the cell |
| Mod+S | Save all pending changes |
| Mod+Alt+Backspace | Discard all pending changes |
| Esc | With no cell being edited: discard all pending changes, asking first |
| Mod+Shift+D | Show or hide the SQL of the pending changes |
| Mod+Alt+Down, Mod+Alt+Up | Next and previous error: a cell to fix, or a row a save failed on. Past the last it starts again at the first |

## SQL editor

| Keys | Do |
| --- | --- |
| Mod+T | New SQL editor |
| Mod+Enter | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
| Mod+Shift+Enter | Run all |
| Mod+E | [Explain](/sql-editor/#plans) the statement at the cursor, in the mode picked last |
| Mod+Alt+E | Explain analyze the statement at the cursor: run it, measure it, roll it back |
| Up, Down; Enter; Esc | In the Explain menu, which the Explain button's ▾ opens: move; run the highlighted mode; close |
| Enter; Esc | When Explain analyze asks before running a statement that writes: run and roll back (explain without running, where that is all it offers); cancel |
| Mod+. | Cancel the run |
| Mod+Shift+F | Format |
| Mod+K | [Ask](/sql-editor/#ask): describe a query in plain words. In its line, Enter sends and Esc closes |
| Mod+G | In Ask's line: What is sent? |
| Mod+Shift+S | [Save as query](/saved-queries/#save-a-query): the statement at the cursor. In a saved query's tab, save it |
| Mod+Alt+Enter | In a saved query's tab: [run it](/saved-queries/#run-a-saved-query) from its form |
| Mod+Alt+P | In a saved query's tab: [publish it](/saved-queries/#publish), or review its changes |
| Up, Down; Enter; Esc | In the list of Ask's **+ table**: move; add the highlighted table; close |
| Up, Down; Enter; Esc | When [the assistant asks](/sql-editor/#when-the-assistant-asks) which reading you mean: move; pick it and ask again; drop the question |
| Tab; Mod+Enter; Esc | With a suggested block showing: accept it; accept and run it alone; discard it |
| Mod+K | With a suggested block showing: [refine it](/sql-editor/#ask) |
| Tab, Shift+Tab | Indent, outdent: at the cursor, or every line of the selection |
| Mod+Shift+M | Switch between read-only and read-write runs |
| Mod+Alt+C | [Copy as](/browsing-data/#copying): the cells picked in the result, in a format |
| Mod+Shift+E | [Export the result](/browsing-data/#exporting-a-sql-result), from the script or its rows. With a selection it starts on the selected rows |
| Mod+Alt+Down, Mod+Alt+Up | Put the cursor where the last run's error is, while the script is the one that ran |
| Ctrl+Space, Mod+I | Complete |
| Up, Down | Move in the completion list |
| Tab | Accept the completion |
| Enter | Accept the completion, except when it stays a line break: [the SQL editor guide says when](/sql-editor/#completion) |
| Esc | Close the completion list |
| Ctrl+[ | With [vim keybindings](/sql-editor/#vim): as :key[Esc] |
| Ctrl+R | With vim keybindings, in normal mode: redo |

On an `EXPLAIN` [plan](/sql-editor/#plans) in Results:

| Keys | Do |
| --- | --- |
| Up, Down | Move among the operations |
| Left, Right | Fold or open an operation, or go to its parent or its first child |
| Enter | Show the operation's details |
| :key[Ctrl+Cmd+1]{win="Alt+1"} | Show the plan as a tree |
| :key[Ctrl+Cmd+2]{win="Alt+2"} | Show the plan as PostgreSQL wrote it (Raw) |
| Mod+C | Copy the plan: all of it, or the selected text in Raw |

In the [History tab](/sql-editor/#history):

| Keys | Do |
| --- | --- |
| Up, Down | Move among the statements |
| Mod+Enter | Run the selected read again, in a new SQL editor |
| Mod+C | Copy the selected statement |
| Mod+F | Search the statements |
| Mod+Alt+A | On an agent's statement: show its call in the Agents Log |
| Esc | Keep the history, when Clear history… asks |

In a [replay](/agents/#replay-a-call) of an agent's call:

| Keys | Do |
| --- | --- |
| Mod+Enter | Run it |
| Mod+. | Cancel the run |
| Arrows, Page Up, Page Down, Home, End | Move in the rows it answered |

::::

::::look{omarchy all}
## The Omarchy look

The Omarchy look has keys of its own: vim letters, a `:` prompt, letters
for its dialogs, and other chords where these would take one of vim's.
This section lists the keys of the Omarchy look, grouped by where they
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
| Ctrl+Shift+T | [Reopen the last closed tab](/sql-editor/#reopen-a-closed-tab), and pressed again the one before it |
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
| `:review` | [Review programmatic access](/agents/#review-programmatic-access) |
| `:proposals` | Show the [changes programs proposed](/proposed-changes/#review-a-proposal) |
| `:history` | Show the [History tab](/sql-editor/#history) |
| `:history clear` | Clear this connection's history, once you answer `y` |
| `:keys default` | Open every key in force in your editor, as `settings.toml` spells them, commented: a file to copy lines from, written again each time and never read |
| `:keys cheatsheet` | Save the keys in force as a Markdown cheat sheet, where you say |
| `:set calendar`, `:set nocalendar` | Show or hide the [calendar](/editing-data/#the-calendar) under a date's editor, saved as its switch in Settings is |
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
| `Ctrl+E` | [Export](/browsing-data/#exporting) the table or view picked: it opens, with the export's float over it |
| `Esc` | Close |

### The picker

| Keys | Do |
| --- | --- |
| `j` `k`, arrows | Move |
| Enter | Connect, or show the connection if it is open already |
| Shift+Enter | Open one more window of it |
| `n` | New connection |
| `I` | Import connections from another app's file |
| `e` | Edit |
| `yy` then `p` | Duplicate |
| `dd` | Delete, once you say so: `y` deletes it, `n` or Esc keeps it |
| `/` | Filter the list |
| `m` | Move the connection to a group: `j` `k`, Enter to pick one, Esc. **new group…** asks for its name in the status line |
| `R` | Rename the connection's group in the status line: Enter renames, Esc keeps. A connection with no group of its own says so |
| `g` | Head the list by group or by environment |
| `a` | What agents may do on the connection: `j` `k`, Enter to set it, `t` for its Agents tab, Esc |
| Esc | Cancel connecting |

<a class="shot" href="/assets/images/omarchy-connections.webp"><img src="/assets/images/omarchy-connections.webp" alt="The connection picker in the Omarchy look, with its keys along the bottom" width="2560" height="1600" loading="lazy"></a>

### The connection form

| Keys | Do |
| --- | --- |
| Tab | Next field |
| `u` | Paste a URL |
| `p` | [Start a new connection from a 1Password item](/connections/#start-from-a-1password-item) |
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

In browse…'s lists of 1Password:

| Keys | Do |
| --- | --- |
| Ctrl+N, Ctrl+P | Move the highlight (Down and Up too); the search keeps the keyboard |
| Enter | Open the highlighted account, vault or item, or put the highlighted field in the form |
| Ctrl+O | Back to the list before |
| Esc | Close the lists. The form stays open |

<a class="shot" href="/assets/images/omarchy-connection-edit.webp"><img src="/assets/images/omarchy-connection-edit.webp" alt="The connection form in the Omarchy look, for a production database behind an SSH tunnel" width="2200" height="2032" loading="lazy"></a>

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
| `E` | [Export](/browsing-data/#exporting) the table under the cursor: it opens, with the export's float over it |
| Right-click | A table's or view's menu: open, structure, ddl, copy name, export… |
| Ctrl+B | Hide the sidebar |

A group's tables are drawn two cells in, with a `│` before them and
without the group's prefix. The status line names the table under the
cursor in full: `book_covers · table · 13 rows`.

### A Redis window

| Keys | Do |
| --- | --- |
| `j` `k`, arrows, Home, End | Move in the keys |
| Enter | Open the key, or open or close the group |
| `za` | Fold the group the cursor is in |
| `/` | Filter the keys by a pattern |
| `r` | Scan the keys again |
| `y` | Copy the value |
| `Y` | Copy the key |
| Ctrl+Shift+D | Switch database |

### A ClickHouse window

The keys of tables and the SQL editor are the same, but for these:

| Keys | Do |
| --- | --- |
| `/` | On the rows, open the filter bar: a WHERE line is not run on ClickHouse |
| `R` | Read the table again, or with no tab open the databases and the server |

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
| `u` | [Reopen the last closed tab](/sql-editor/#reopen-a-closed-tab) |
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
| `gf`, `gF` | [Filter by the cell's value](/browsing-data/#filter-by-a-cells-value), or filter it out |
| `gd` | Follow the selected foreign key. On a row whose delete a foreign key refused, open the rows that hold it |
| `gr` | Show [what points at the row](/browsing-data/#what-points-at-a-row) in the row panel. `j`, `k` and the arrows move in the list, Enter opens the rows, Esc goes back |
| `ga` | Show the Agents tab |
| `v` then `y` | Copy the cell |
| `R` | Reload |
| Ctrl+C | Cancel the running query |
| `r`, `s`, `S` | Show the rows, the structure or the DDL, from any of them |
| `t`, `e`, `x` | A Files table whose file could not be read, while its banner shows: read the column of the value as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the connection opens again with it; skipping closes the table. `s` still shows the structure |
| `:ddl` | The DDL view of the table under the sidebar's cursor (with the keyboard in the sidebar), or else of the table in front |
| `E`, `:export` | [Export](/browsing-data/#exporting) the table: the float. With a selection it starts on the selected rows, and a block on its columns. Tab moves, Space or Enter chooses, Enter on the save to line exports, Ctrl+R shows the SQL it runs, Esc closes. On the save to line, the names of its folder that start with what you typed are listed: Ctrl+N and Ctrl+P move, Enter takes one, Esc closes the list. Ctrl+O picks the file in the desktop's save dialog. In its column list Space includes, `K` and `J` move, `a` takes all and `n` none. After a failure `:export` does what its line offers: tries again, shows the SQL after a timeout, the float for another name, or the float on a file when the clipboard could not take the rows. A right-click on the rows offers export selection… too |
| `:export json` | The float, in that format: `csv`, `tsv`, `json`, `jsonl`, `sql` or `md` |
| `:w ~/Downloads/reviews.csv` | Export the table now, in the format of the ending, with its filter and sort. A name without a folder goes to your downloads folder. `:w!` replaces a file that is there |
| `:export cancel` | Stop the running export: nothing is saved. With two or more running, a list of them: a digit, or Ctrl+N and Ctrl+P then Enter, cancels the one picked, Esc closes it |
| `go` | While the status line says an export is done: open its folder (of the one it names, with several) |
| Esc | While the status line says an export failed: put it away (the one it names) |

`V` then `y` copies whole rows, with tabs between the values.

### The Agents tab

| Keys | Do |
| --- | --- |
| `y` | Copy the command that tries the command line on this connection |
| `o` | Turn programmatic access on, while it is off |
| `s` | Settings › Agents & CLI, while access is off or no agent is here |
| `e` | Allow agents on this connection, while their access is off |
| `j` / `k` | Move among the agents' sessions: those here, then those elsewhere |
| `p` | Show the changes programs proposed |
| Space | In a proposed change's review: tick the box, approve or reject, whichever has the keyboard. Enter presses none of them |
| `S` | Stop the selected session, wherever it works |
| `X` | Stop every agent here, and turn this connection's access off |
| Enter | Show the window of the connection the selected agent works on |
| `l` | Show the log of agents' calls, and back |
| `L` | In the log, every connection's calls, or this one's |
| `/` | In the log, open its filters: the search, the agent and the result. Tab moves among them, Enter or Space picks |
| Enter | In the log, show the selected call's details, and close them |
| `o` | In the log, open the selected call's statement in a SQL editor, read-only and not run |
| `i` | In the log, show the investigations, and the calls again |
| `Y` | In the log, copy the selected call's reference |
| `r` | In the log, open the selected call's [replay](/agents/#replay-a-call), and run nothing |
| Ctrl+Enter | In a replay, run it |
| Ctrl+C | In a replay, cancel the run |
| `j` / `k`, arrows | In a replay, move in the rows it answered |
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
[Editing data](/editing-data/#the-label-column) says
what it does. A key or a column of bytes is not taken, and the status line
says why.

### The DDL view

`S` (or `ddl` in a table's header) shows its definition as text, as
[Browsing data](/browsing-data/#ddl) says: read-only,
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
| `E` | [Export](/browsing-data/#exporting) the panel's row alone: the float |
| Ctrl+H | Back to the grid, on that field's cell |
| Esc | From its fields, back to the rows. From the rows, close it |

### Editing in the Omarchy look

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
| `gy` | [Copy as](/browsing-data/#copying): the selection, or the cursor's row, in a format. One letter picks: `c` csv, `t` tsv, `j` json, `m` markdown, `s` sql insert, `n` column names. Ctrl+N and Ctrl+P move, Enter picks, Esc closes. In the row panel it copies the row, but not a new one. A selection past the clipboard's limit copies nothing: the line ends `E export`, the selection stays, and `E` opens the float on it in that format, to a file |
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

On a table, `:w`, `:e!` and `:diff` act on the pending changes. The `:`
prompt's other commands are in the tables of
[The Omarchy look](#the-omarchy-look), each with where it works.

<a class="shot" href="/assets/images/omarchy-edit-review.webp"><img src="/assets/images/omarchy-edit-review.webp" alt="The :diff panel above the status line, showing the statement a save will run" width="2560" height="1600" loading="lazy"></a>

A save can ask you something first. Each question has its own keys:

| Question | Keys |
| --- | --- |
| A save to production | Type the database's name, then Enter. Where the connection names no database, its own name. Esc goes back |
| A row that changed on the server | `o` overwrite, `s` use the server's values, `k` or Esc keep mine and reload. PgUp and PgDn scroll |
| A row that was deleted on the server | `d` discard my changes, `k` or Esc keep them pending |
| Leaving with pending changes | `w` write, `d` discard, Esc stay |

<a class="shot" href="/assets/images/omarchy-edit-conflict.webp"><img src="/assets/images/omarchy-edit-conflict.webp" alt="The conflict box in the Omarchy look, with a letter for each answer" width="2560" height="1600" loading="lazy"></a>

### The SQL editor

| Keys | Do |
| --- | --- |
| Ctrl+Enter | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
| Ctrl+Shift+Enter | Run all |
| Ctrl+E | [Explain](/sql-editor/#plans) the statement at the cursor, in the mode picked last |
| Ctrl+Shift+E | Open the Explain menu. The status line says MENU while it is open |
| `j` `k`; Enter; Esc | In the Explain menu: move; run the highlighted mode; close |
| Enter; `e`; Esc | When Explain analyze asks before running a statement that writes, and the status line says ASK: run and roll back (explain without running, where that is all it offers); explain without running; cancel |
| Ctrl+C | Cancel the run, while one runs. With none running it copies |
| Esc, Ctrl+[ | In insert mode, normal mode. In normal mode, leave the editor: the letters below are read from then on |
| Ctrl+R | In normal mode: redo |
| vim's keys | In normal and visual mode: moves, `d` `c` `y`, `p`, `u` and Ctrl+R, `v` and `V`, as the [SQL editor guide](/sql-editor/#vim) lists them |
| Ctrl+J | Give the keyboard to the results. Ctrl+K gives it back to the script |
| `]e`, `[e` | Put the cursor where the last run's error is, while the script is the one that ran |
| Ctrl+K | With the keyboard in the script: [Ask](/sql-editor/#ask). In the `ask>` line, Enter sends and Esc closes. With a suggested block showing, the `refine>` line refines it |
| Ctrl+G | In the `ask>` line: what is sent, under it. There `+` adds a table, `x` takes out the last one added, `y` copies the full payload, `f` forgets the connection's remembered readings, `n` turns [your descriptions and published queries](/sql-editor/#your-descriptions-and-published-queries) on or off for the connection, and Esc goes back to the line |
| Ctrl+Alt+S | [Save as query](/saved-queries/#save-a-query): the statement at the cursor. In a saved query's tab, save it |
| Ctrl+Alt+Enter | In a saved query's tab: [run it](/saved-queries/#run-a-saved-query) from its form |
| Ctrl+Alt+P | In a saved query's tab: [publish it](/saved-queries/#publish), or review its changes |
| `j` `k`; Enter; Esc | When [the assistant asks](/sql-editor/#when-the-assistant-asks) which reading you mean: move; pick it and ask again; drop the question |
| Ctrl+N, Ctrl+P; Enter; Esc | In the `add table>` list: move; add the highlighted table; back to what is sent |
| Tab; Ctrl+Enter; Esc | With a suggested block showing: accept it; accept and run it alone; discard it |
| `=` | Format, with the keyboard out of the text. In normal mode, `==` formats the statement at the cursor and `gg=G` all of it |
| Tab, Shift+Tab | Indent, outdent, in the text: at the cursor, or every line of the selection |
| `:ro`, `:rw` | Read-only and read-write runs, from normal mode or with the keyboard out of the text |
| `:w` | Nothing: vim's write, where the editor has nothing to write, and never writes to the database |
| `:export`, `:export json` | [Export the result](/browsing-data/#exporting-a-sql-result): the float, in a format if you name one |
| `:w ~/Downloads/query-1.csv` | Export the result's loaded rows now, in the format of the ending. `:w!` replaces a file that is there |
| Ctrl+Space | Complete |
| `y`; `n`, Enter or Esc | When the status line asks before a run that changes every row of a table (an `UPDATE` or a `DELETE` without `WHERE`, a `TRUNCATE`): run it; do not |

<a class="shot" href="/assets/images/omarchy-sql.webp"><img src="/assets/images/omarchy-sql.webp" alt="A SQL editor in the Omarchy look, with its result under it and the run keys in the status line" width="2560" height="1600" loading="lazy"></a>

While the completion list is open:

| Keys | Do |
| --- | --- |
| Up, Down, Ctrl+P, Ctrl+N | Move in the list |
| Tab | Accept |
| Enter | Accept, except when it stays a line break: [the SQL editor guide says when](/sql-editor/#completion) |
| Esc | Close the list |

On a plan in the results (the status line says PLAN):

| Keys | Do |
| --- | --- |
| `j` `k`, `h` `l` | Move among the operations, and fold or open one |
| `za` | Fold or open the branch |
| `gg`, `G` | First and last line |
| Enter | Show the operation's details |
| `t`, `r` | Show the plan as a tree, or as the text PostgreSQL wrote |
| `yy` | Copy the plan |
| Ctrl+K | Give the keyboard back to the script |

On a result, with the keyboard out of the editor:

| Keys | Do |
| --- | --- |
| `j` `k`, `h` `l` | Move in the result |
| `v`, Ctrl+V, `V` | Select cells, a block, or whole rows, as in a table. `y` copies the selection and Esc leaves it |
| `gy` | [Copy as](/browsing-data/#copying): the selection in a format |
| `E` | [Export the result](/browsing-data/#exporting-a-sql-result): the float. With a selection it starts on the selected rows. In it, run again without the limit is offered where `a` (show all) is |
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
| `h` `l` | Change the option; on the AI assistant pane's model row, the model before or after. On the language row: System, English, Português (Brasil), then Русский; System is there only where Tabletist has a translation of the system's language, and `R` puts it back either way |
| Space | Toggle the option, or start at login on the Agents & CLI pane |
| Ctrl+H, Ctrl+L | The pane before or after: General, Appearance, Editor, Keyboard, AI assistant, Agents & CLI, Updates |
| Enter | On the Agents & CLI pane, what the row's hint says: show the calls or the log, open Connections, test the command line, copy the agent instructions, open a guide, review what waits for you, or start, stop and restart the background service. On the Editor pane's keep row: show the History tab. On the AI assistant pane's api key row, where the keyring keeps the key: open a line to paste or type the key on; there Enter saves it and Esc leaves it, and the pane's letters are letters of the key |
| `y` | On the Agents & CLI pane: copy the agent instructions. On the Updates pane, where your package manager, Homebrew or cargo updates Tabletist: copy its command |
| `t` | On the AI assistant pane: test the API key |
| `x` | On the AI assistant pane: forget the key the keyring keeps |
| `c` | On the Updates pane: check for a newer version now |
| `n` | On the Updates pane, while a version is offered: its release notes in `$PAGER` (`less` without one), in a terminal; where none can be started, its page in the browser |
| `S` | On the Updates pane: skip the version offered |
| `U` | On the Updates pane: download and install the version offered; once it is ready, restart into it; with work open, restart when it is done, or, pressed again, don't; after a download or an install that failed, download it again |
| Ctrl+C | On the Updates pane: cancel the download |
| Ctrl+E | Open `settings.toml` in your editor |
| `R` | Reset the option; on the AI assistant pane's model row, back to the provider's default. The programmatic access switch is left as it is |
| `D`, `n` | On the Editor pane, once keep is set to don't keep: delete the history kept, or keep it |
| Esc | Close |

### Settings › Keyboard

The Keyboard pane lists the commands by group, each with the scope its
keys work in and the keys, and changes them: the defaults are the ones in
this section. A command marked `not built yet` has its keys kept for it, and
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
::::
