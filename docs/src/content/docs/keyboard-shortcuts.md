---
title: Keyboard shortcuts
description: The keys of the macOS and Windows looks, and where the Omarchy look's keys are.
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

:::look{all}
The same keys are written out for one system in
[Tabletist on macOS](/tabletist/macos/#the-keyboard) and
[Omarchy keys](/tabletist/omarchy-keys/).
:::
::::

## Changing a key

:::look{omarchy}
**Settings › Keyboard** changes the keys in the Omarchy look too, with
keys of its own:
[Omarchy keys](/tabletist/omarchy-keys/#settings--keyboard) lists them.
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

A few commands are not built yet, among them Ask AI, Explain and Commit:
the pane lists them with the keys they will have, marked **Not built
yet**, and those keys do nothing until the command is built. You can
still change them. The cheat sheet marks them too.

Some keys cannot be changed: they are dimmed. The keys you change are kept
in `settings.toml`, in
[tables of their own](/tabletist/settings-file/#the-keys).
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

## The window

| Keys | Do |
| --- | --- |
| Mod+P | Quick open:look[ (Ctrl+P in the Omarchy look too)]{all}. In it, :key[Up] and :key[Down] move, :key[Enter] opens, :key[Tab] searches every open connection and :key[Esc] closes. :look[On macOS and Windows, ]{all}:key[Alt+Enter] opens a SQL editor reading the rows, and `>` typed first lists the commands alone (and, with a word after it, the settings). :key[Mod+Shift+E] ([Export](/tabletist/browsing-data/#exporting):look[, Ctrl+E in the Omarchy look]{all}) opens the table or view picked, with the export over it |
| Mod+Shift+' | Move the keyboard to the newest [export's toast](/tabletist/browsing-data/#exporting). :key[Tab] and :key[Shift+Tab] go round every toast's buttons, :key[Esc] gives the keyboard back.:look[ The Omarchy look has no such key: its status line has no buttons]{all} |
| Mod+B | Show or hide the sidebar |
| Mod+Alt+A | Show the Agents tab |
| Mod+Y | Show the [History tab](/tabletist/sql-editor/#history). Not while you type in a text field, where it is redo |
| Mod+W | Close the tab |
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
| Mod+R | Reload |
| Mod+. | Cancel the running query |
| Mod+I | Open the row panel, with the keyboard on its fields. :key[Esc] goes back to the rows |
| Mod+Shift+R | Show or hide the row panel |
| Mod+C | Copy the selection, or the cell |
| Mod+Shift+C | Copy the selected rows |
| :key[Ctrl+Cmd+1, 2, 3]{win="Alt+1, 2, 3"} | Show the rows, the structure, the DDL |

On a JSON field of the row panel, Right goes into its tree. There:

| Keys | Do |
| --- | --- |
| Up, Down, Home, End | Move by line, the closing `}` and `]` lines too |
| Right | Open a folded node, or go to an open one's first child |
| Left | Fold an open node, or go up to its parent. On the folded root, back to the field |
| Mod+C | [Copy the line's value](/tabletist/browsing-data/#the-row-panel) |
| :key[Cmd+Alt+C]{win="Ctrl+Shift+C"} | Copy the line's path |
| Shift+F10 | Open the line's menu |
| Esc | Back to the field |

In a table's [Structure view](/tabletist/browsing-data/#structure):

| Keys | Do |
| --- | --- |
| Mod+L | Choose the column that labels the table's rows for foreign keys |
| Up, Down | Move by column |
| Mod+Alt+L | Use the column under the cursor as that label |

The last two work with the keyboard on the view's columns: click a
column's line, or come to them with :key[Tab] or :key[F6].

In a table's [DDL view](/tabletist/browsing-data/#ddl):

| Keys | Do |
| --- | --- |
| Mod+Shift+C | Copy the DDL: the selected text, or all of it |
| Alt+Enter | Open the DDL in a new SQL editor |

In a [Redis](/tabletist/connections/#redis) window:

| Keys | Do |
| --- | --- |
| Arrows, Home, End | Move in the keys. Right opens a group, Left closes it or goes to its group |
| Enter | Open the key, or open or close the group |
| Mod+F | Filter the keys by a pattern |
| Mod+R | Scan the keys again |
| Mod+Shift+D | Switch database |
| Mod+C | Copy the value's selected cell |

## Editing

:::look{all}
These are the keys of the macOS and Windows looks. The Omarchy look has
[its own](/tabletist/omarchy-keys/#editing).
:::

| Keys | Do |
| --- | --- |
| Enter, F2 | Edit the cell. Typing on a selected cell starts an edit too, and so does a double-click |
| Mod+N | [Add a row](/tabletist/editing-data/#add-a-row), at the top of the grid, while a table's rows are in front |
| Down | On the table's last row, on its last page: add a row below it |
| Mod+D | [Duplicate the selected rows](/tabletist/editing-data/#duplicate-a-row), as new rows at the top of the grid |
| Backspace, Delete | [Delete the row](/tabletist/editing-data/#delete-a-row): mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
| Shift+arrows | [Select cells](/tabletist/browsing-data/#selecting) from the selected one. :key[Shift] with a click, or a drag, selects through to the clicked cell. :key[Backspace] then [deletes their rows](/tabletist/editing-data/#delete-a-row) |
| Click a row's number | Select the row. Shift-click selects through to another, :look[Mod-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux} adds or takes out one |
| Shift+Space | Select the rows of the selected cells |
| Mod+A | Select every row loaded |
| Mod+C, Mod+Shift+C | Copy the selection as tab-separated values, or its rows whole. One cell is copied as it is |
| Mod+Alt+C | [Copy as](/tabletist/browsing-data/#copying): the selection in CSV (C), TSV (T), JSON (J), Markdown (M), SQL INSERT (S), or its column names (N). :key[Up] and :key[Down] move, :key[Enter] picks, :key[Esc] closes |
| Mod+Shift+E | [Export](/tabletist/browsing-data/#exporting) the table in front, the one selected in the sidebar, or [a SQL editor's result](/tabletist/browsing-data/#exporting-a-sql-result); on the row panel, its row alone. In the sheet :key[Enter] exports, :key[Esc] closes, and :key[Alt+Up] and :key[Alt+Down] move a chosen column |
| Enter, Tab, Shift+Tab | Keep the edit and move down, right or left |
| Alt+Enter | Open the large editor. In it, :key[Mod+Enter] applies and :key[Esc] cancels |
| Esc | Cancel the edit |
| Mod+L | In a foreign key cell's list: [choose the column that labels it](/tabletist/editing-data/#the-label-column). In the chooser, :key[Up] and :key[Down] move, :key[Enter] chooses and :key[Esc] closes |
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
| Mod+. | Cancel the run |
| Mod+Shift+F | Format |
| Tab, Shift+Tab | Indent, outdent: at the cursor, or every line of the selection |
| Mod+Shift+M | Switch between read-only and read-write runs |
| Mod+Alt+C | [Copy as](/tabletist/browsing-data/#copying): the cells picked in the result, in a format |
| Mod+Shift+E | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result), from the script or its rows. With a selection it starts on the selected rows |
| Mod+Alt+Down, Mod+Alt+Up | Put the cursor where the last run's error is, while the script is the one that ran |
| Ctrl+Space, Mod+I | Complete |
| Up, Down | Move in the completion list |
| Tab | Accept the completion |
| Enter | Accept the completion, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
| Esc | Close the completion list |
| Ctrl+[ | With [vim keybindings](/tabletist/sql-editor/#vim): as :key[Esc] |
| Ctrl+R | With vim keybindings, in normal mode: redo |

In the [History tab](/tabletist/sql-editor/#history):

| Keys | Do |
| --- | --- |
| Up, Down | Move among the statements |
| Mod+Enter | Run the selected read again, in a new SQL editor |
| Mod+C | Copy the selected statement |
| Mod+F | Search the statements |
| Mod+Alt+A | On an agent's statement: show its call in the Agents Log |
| Esc | Keep the history, when Clear history… asks |

::::

::::look{omarchy all}
## The Omarchy look

:::note
The Omarchy look has keys of its own: vim letters, a `:` prompt, letters
for its dialogs, and other chords where these would take one of vim's.
All of them are listed in
[Omarchy keys](/tabletist/omarchy-keys/).
:::
::::
