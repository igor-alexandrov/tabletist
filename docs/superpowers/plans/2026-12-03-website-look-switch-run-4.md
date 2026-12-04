# The website's look switch, run 4: one page for the looks, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Looks group (The Omarchy look, Omarchy keys, Tabletist on macOS) with one page, Your look, that follows the switch, and move the Omarchy keys into Keyboard shortcuts.

**Architecture:** No code changes. `your-look.md` has an opening every look reads and a `::::look` part per look. Keyboard shortcuts' Omarchy look section takes Omarchy keys' text and tables. The three old pages stay as short pages that say where their text went, and `src/moved.json` sends each of their anchors on (`MovedAnchors.astro`; `npm run check` fails on an entry that does not land).

**Tech Stack:** Astro 7.3.6, Starlight 0.43.2, `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-02-website-look-switch-design.md`, section 10, section 11 and Decisions ("While building run 4"). Run 3c's plan: `docs/superpowers/plans/2026-12-03-website-look-switch-run-3c.md`.

This is run 4 of 5, the last, from `main` after #429.

## Files

- Modify `docs/src/content/docs/keyboard-shortcuts.md`.
- Create `docs/src/content/docs/your-look.md`; modify `docs/src/sidebar.mjs`.
- Rewrite `omarchy.md`, `omarchy-keys.md` and `macos.md` as short pages; modify `docs/src/moved.json`, the pages that linked to them (`editing-data.md`, `browsing-data.md`, `agents.md`, `what-is-tabletist.md`, `index.mdx`), `AGENTS.md` and the spec.

Run `npm`, `node` and `npx` from `docs/` and `git` from the repository root. Every commit builds.

## What the app does, checked against the code

- **Windows.** The title bar is Windows' own (the chips sit in it on macOS only, `src/entrypoint.rs`); the bar of connections under it drags and maximizes the window (`src/ui/widgets.rs`). The menu bar is File, Edit, View, Query, Window and Help with Alt access keys (`src/menu.rs`, `crates/tabletist-menubar`): File ends with Settings… and Exit, Help has Keyboard Shortcuts, Check for Updates… and About Tabletist. Light and dark follow Windows. The interface and the grid are drawn in Inter, so Data font sets only the size. The checkbox says Keyring; passwords go to Credential Manager under a name ending `dev.tabletist.Tabletist` (`crates/tabletist-core/src/secrets.rs`). The SSH agent is `IdentityAgent`'s pipe, then `\\.\pipe\openssh-ssh-agent`, then Pageant (`crates/tabletist-db/src/ssh.rs`). Settings' link says Show in Explorer. Updates are never installed by the app on Windows (`DOWNLOADS = !cfg!(windows)`, `crates/tabletist-core/src/update.rs`).
- **Linux's classic look.** `Look::macos().with_keys(Layout::Windows)`; `[appearance] look = "classic"`; no menu bar; IBM Plex Mono or JetBrains Mono for data, no installed fonts; Keyring checkbox, the Secret Service under `dev.tabletist.Tabletist`; Show in folder; the AppImage and the portable archive install updates themselves. It does not follow the desktop's light or dark: winit gives no system theme on Linux, and System draws dark, so the page names only Settings › Appearance's choice.

## The rules

- Each part's headings are unique across the page ("Files on macOS", "Files on Windows"), so no anchor gets a number, and "On this page" shows only the chosen look's.
- In a part, keys in sentences are `:key`, with Mod where the look writes Cmd or Ctrl.
- The old pages' ids are read from their built HTML before they change: `omarchy/` themes, pinning-a-theme, your-own-colors, the-settings-screen, the-font-and-its-size, and the ids it sent to Omarchy keys; `omarchy-keys/` everywhere to settings--keyboard; `macos/` install to files.

---

### Task 1: Keyboard shortcuts takes the Omarchy keys

**Files:**
- Modify: `docs/src/content/docs/keyboard-shortcuts.md`

- [ ] **Step 1: Move the text**

Omarchy keys' opening and tables replace the note in the Omarchy look section, its headings a level down; Editing becomes "Editing in the Omarchy look"; the pointers to Tabletist on macOS and Omarchy keys go to this page's own sections.

````diff
diff --git a/docs/src/content/docs/keyboard-shortcuts.md b/docs/src/content/docs/keyboard-shortcuts.md
index eb0ed490..435bf469 100644
--- a/docs/src/content/docs/keyboard-shortcuts.md
+++ b/docs/src/content/docs/keyboard-shortcuts.md
@@ -1,6 +1,6 @@
 ---
 title: Keyboard shortcuts
-description: The keys of the macOS and Windows looks, and where the Omarchy look's keys are.
+description: The keys of each look, macOS, Windows, Linux's classic look and the Omarchy look, grouped by where they work.
 ---
 
 ::::look{mac win linux all}
@@ -31,20 +31,14 @@ shortcut now: Tables, Data, Structure, DDL, SQL editor, Results, Row panel,
 Agents or Start. It says the same after a click, :key[F6] or a key, and shows
 nothing while a dialog is open.
 :look[The Omarchy look names that part's keys on its status line instead.]{all}
-
-:::look{all}
-The same keys are written out for one system in
-[Tabletist on macOS](/tabletist/macos/#the-keyboard) and
-[Omarchy keys](/tabletist/omarchy-keys/).
-:::
 ::::
 
 ## Changing a key
 
 :::look{omarchy}
 **Settings › Keyboard** changes the keys in the Omarchy look too, with
-keys of its own:
-[Omarchy keys](/tabletist/omarchy-keys/#settings--keyboard) lists them.
+keys of its own: [Settings › Keyboard](/tabletist/keyboard-shortcuts/#settings--keyboard)
+in the Omarchy look's keys lists them.
 :::
 
 ::::look{mac win linux all}
@@ -198,7 +192,7 @@ In a table's [DDL view](/tabletist/browsing-data/#ddl):
 
 :::look{all}
 These are the keys of the macOS and Windows looks. The Omarchy look has
-[its own](/tabletist/omarchy-keys/#editing).
+[its own](/tabletist/keyboard-shortcuts/#editing-in-the-omarchy-look).
 :::
 
 | Keys | Do |
@@ -267,10 +261,434 @@ In the [History tab](/tabletist/sql-editor/#history):
 ::::look{omarchy all}
 ## The Omarchy look
 
-:::note
 The Omarchy look has keys of its own: vim letters, a `:` prompt, letters
 for its dialogs, and other chords where these would take one of vim's.
-All of them are listed in
-[Omarchy keys](/tabletist/omarchy-keys/).
-:::
+This section lists the keys of the Omarchy look, grouped by where they
+work. The status line along the bottom shows the ones that work where you
+are: the keys of the part that has the keyboard (the sidebar, its filter,
+the rows, the row panel, a SQL editor's script or its results), with
+`ctrl+h/l panes` wherever Ctrl+H and Ctrl+L move to another part. The app's own list (`?`) is shorter: it leaves out the keys of the
+dialogs and of the lists that open in an editor.
+
+A letter does its job when no text field has the keyboard. While a field
+has it, letters are typed into the field, and Esc gives the keyboard
+back. With vim keybindings (the look's own), the SQL editor has vim's
+modes besides: there Esc goes from insert mode to normal mode, and a
+second Esc gives the keyboard back.
+
+### Everywhere
+
+| Keys | Do |
+| --- | --- |
+| Ctrl+Shift+C | Open the connection picker. While you type in a field it copies what is selected instead |
+| Ctrl+Shift+1 to 9, Ctrl+Tab, Ctrl+Shift+Tab | Switch connection |
+| Ctrl+Shift+W | Close the connection |
+| Ctrl+T | New SQL editor |
+| Ctrl+Shift+D | Switch database, where the server has another. In its menu Ctrl+Enter opens the database in a new window instead |
+| Alt+1 to 9 | Go to that tab |
+| Ctrl+Shift+[ and ] | Previous and next tab |
+| Ctrl+W | Close the tab. While you type in a field it deletes a word instead; in the SQL editor's normal mode it does neither |
+| Ctrl+B | Show or hide the sidebar |
+| Ctrl+H, Ctrl+L | Move between the parts of the window |
+| Ctrl+K, Ctrl+J | In a SQL editor: up to the script, down to its results |
+| F6, Shift+F6 | Next and previous part of the window |
+| Ctrl+, | Settings |
+| Ctrl+=, Ctrl+-, Ctrl+0 | Larger and smaller text, or back to 13: the whole window, under a dialog too |
+| `:agents` | Show the Agents tab |
+| `:agents log` | Show the Agents tab's log |
+| `:history` | Show the [History tab](/tabletist/sql-editor/#history) |
+| `:history clear` | Clear this connection's history, once you answer `y` |
+| `:keys default` | Open every key in force in your editor, as `settings.toml` spells them, commented: a file to copy lines from, written again each time and never read |
+| `:keys cheatsheet` | Save the keys in force as a Markdown cheat sheet, where you say |
+| `:set calendar`, `:set nocalendar` | Show or hide the [calendar](/tabletist/editing-data/#the-calendar) under a date's editor, saved as its switch in Settings is |
+| `:update` | Show Settings › Updates, and check for a newer version there. Where Tabletist can install it, the footer asks `install <version> and restart?`: `y` downloads it and, once it is ready, restarts as Restart now does: with work open, the block lists the work, and `U` restarts when it is done; `n`, `N` or Esc does not |
+| `?` | The list of keys. Type to filter it by name, group or keys (`ctrl+r`), or press keys with Ctrl or Alt held to list the commands they are keys of. Esc clears the filter, then closes |
+
+Ctrl+P opens quick open from any pane: a picker at the top of the
+window that finds a table or view by name, in this connection or (Tab)
+in every open one. With nothing typed it lists what you opened lately,
+numbered; once you type, it lists what matches. Its commands stay on `:`.
+`/` in the sidebar still filters the sidebar's list.
+
+| Keys | Do |
+| --- | --- |
+| `Ctrl+P` | Open it |
+| `Ctrl+N`, `Ctrl+P`, Down, Up | Move in the list |
+| `Enter` | Open the one picked, or show its tab where it has one |
+| `1` to `9` | With nothing typed: open that recent. Once you type, digits are typed |
+| `Tab` | Search every open connection, or this one again |
+| `Ctrl+E` | [Export](/tabletist/browsing-data/#exporting) the table or view picked: it opens, with the export's float over it |
+| `Esc` | Close |
+
+### The picker
+
+| Keys | Do |
+| --- | --- |
+| `j` `k`, arrows | Move |
+| Enter | Connect, or show the connection if it is open already |
+| Shift+Enter | Open one more window of it |
+| `n` | New connection |
+| `e` | Edit |
+| `yy` then `p` | Duplicate |
+| `dd` | Delete, once you say so: `y` deletes it, `n` or Esc keeps it |
+| `/` | Filter the list |
+| `m` | Move the connection to a group: `j` `k`, Enter to pick one, Esc. **new group…** asks for its name in the status line |
+| `R` | Rename the connection's group in the status line: Enter renames, Esc keeps. A connection with no group of its own says so |
+| `g` | Head the list by group or by environment |
+| `a` | What agents may do on the connection: `j` `k`, Enter to set it, `t` for its Agents tab, Esc |
+| Esc | Cancel connecting |
+
+<a class="shot" href="/tabletist/assets/images/omarchy-connections.webp"><img src="/tabletist/assets/images/omarchy-connections.webp" alt="The connection picker in the Omarchy look, with its keys along the bottom" width="2560" height="1600" loading="lazy"></a>
+
+### The connection form
+
+| Keys | Do |
+| --- | --- |
+| Tab | Next field |
+| `u` | Paste a URL |
+| Ctrl+T | Test |
+| Ctrl+S | Save |
+| Ctrl+Enter | Save and connect |
+| Backspace, Delete | In the empty password field: forget the saved password |
+| Up, Down | In add table…'s or add column…'s list: move. Enter adds the one chosen, or in add column…'s puts a table chosen in the field for its columns, and Esc closes the field. In a Files connection's list of files: move. On a row of its join with saved connections: move to the row above or below |
+| Enter, Space | Choose the choice the cursor is on: a type, an environment, folder or files. On a closed section's heading (a Files connection's reading csv, join with saved connections or agents): open it, and on an open one, close it. On a row of join with saved connections: attach that connection, or let it go. On group: open its list of groups, where Up and Down move and Enter picks; new group… turns it into a field for a new group's name |
+| Ctrl+O | A Files connection: pick its folder, or add files to its list, in the file chooser |
+| Ctrl+N, Ctrl+P | A Files connection's folder, or the add line under its list of files, while the names a typed path starts are listed under it: move (Down and Up too). Enter takes one: a folder lists its own names, a file is added to the list. Esc closes the list. In the add line with nothing listed, Enter adds the path as typed, if it names a file from `/` or `~` |
+| `a` | A Files connection's list: add files |
+| `x` | A Files connection's list: take the file under the cursor off the list. The file stays on disk |
+| `R` | A Files connection's reading csv: take the override the cursor is on off. Other overrides still apply |
+| `t`, `e`, `s` | A Files connection's partial Test: read the column of the value that could not be read as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the Test runs again |
+| Esc | Cancel. In new group…'s field: back to the list of groups |
+
+<a class="shot" href="/tabletist/assets/images/omarchy-connection-edit.webp"><img src="/tabletist/assets/images/omarchy-connection-edit.webp" alt="The connection form in the Omarchy look, for a production database behind an SSH tunnel" width="2200" height="2032" loading="lazy"></a>
+
+### The sidebar
+
+| Keys | Do |
+| --- | --- |
+| `j` `k`, arrows, Home, End | Move |
+| Enter | Open the table or view, or fold or open a group |
+| `za` | Fold or open the group under the cursor; on a table of a group, fold its group |
+| `zM` `zR` | Fold every group, open every group |
+| `/` | Filter the list |
+| Enter, Esc | In the filter: back to the list |
+| `t` | Switch between tree and flat. The connection keeps its choice; Settings › Appearance sets the default |
+| `R` | Reload the list |
+| `ga` | Show the Agents tab |
+| `E` | [Export](/tabletist/browsing-data/#exporting) the table under the cursor: it opens, with the export's float over it |
+| Right-click | A table's or view's menu: open, structure, ddl, copy name, export… |
+| Ctrl+B | Hide the sidebar |
+
+A group's tables are drawn two cells in, with a `│` before them and
+without the group's prefix. The status line names the table under the
+cursor in full: `book_covers · table · 13 rows`.
+
+### The start screen
+
+A window with no tab open shows the start screen in the main pane: the
+connection in one line (a production connection gets its red strip there,
+with `read-only` where it is), the five tables, views and SQL editors you
+opened last on this connection, numbered, and under `start` the ways to
+begin. On your first visit it lists the largest tables instead, from the
+database's statistics, so nothing is queried (a SQLite file lists its
+tables by name). A `/` line under the connection holds the search. The
+status line says `-- START --` while no tab is open. After a connect the
+keyboard is in the sidebar; Ctrl+L gives it to the screen, whose border
+lights, and Ctrl+H puts it back.
+
+| Keys | Do |
+| --- | --- |
+| `1` to `9` | Open that row |
+| `/` | Search the tables and views; type to filter |
+| `t` | New SQL editor |
+| `d` | Switch database, where the server has another |
+| `e` | Edit the connection |
+| `a` | Show the Agents tab |
+
+With the search open, the matches replace the start lists:
+
+| Keys | Do |
+| --- | --- |
+| `Ctrl+N`, `Ctrl+P` | Move down and up the matches |
+| `Enter` | Open the one picked |
+| `Esc` | Clear the search and go back |
+
+### A table
+
+| Keys | Do |
+| --- | --- |
+| `j` `k` | Move by row |
+| `h` `l` | Move by column |
+| Arrows, Page Up, Page Down, Home, End | Move in the grid |
+| Ctrl+Alt+Left and Right | Previous and next page |
+| `/` | Filter with a WHERE line |
+| Ctrl+F | Filter bar |
+| `gd` | Follow the selected foreign key. On a row whose delete a foreign key refused, open the rows that hold it |
+| `ga` | Show the Agents tab |
+| `v` then `y` | Copy the cell |
+| `R` | Reload |
+| Ctrl+C | Cancel the running query |
+| `r`, `s`, `S` | Show the rows, the structure or the DDL, from any of them |
+| `t`, `e`, `x` | A Files table whose file could not be read, while its banner shows: read the column of the value as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the connection opens again with it; skipping closes the table. `s` still shows the structure |
+| `:ddl` | The DDL view of the table under the sidebar's cursor (with the keyboard in the sidebar), or else of the table in front |
+| `E`, `:export` | [Export](/tabletist/browsing-data/#exporting) the table: the float. With a selection it starts on the selected rows, and a block on its columns. Tab moves, Space or Enter chooses, Enter on the save to line exports, Ctrl+R shows the SQL it runs, Esc closes. On the save to line, the names of its folder that start with what you typed are listed: Ctrl+N and Ctrl+P move, Enter takes one, Esc closes the list. Ctrl+O picks the file in the desktop's save dialog. In its column list Space includes, `K` and `J` move, `a` takes all and `n` none. After a failure `:export` does what its line offers: tries again, shows the SQL after a timeout, the float for another name, or the float on a file when the clipboard could not take the rows. A right-click on the rows offers export selection… too |
+| `:export json` | The float, in that format: `csv`, `tsv`, `json`, `jsonl`, `sql` or `md` |
+| `:w ~/Downloads/reviews.csv` | Export the table now, in the format of the ending, with its filter and sort. A name without a folder goes to your downloads folder. `:w!` replaces a file that is there |
+| `:export cancel` | Stop the running export: nothing is saved. With two or more running, a list of them: a digit, or Ctrl+N and Ctrl+P then Enter, cancels the one picked, Esc closes it |
+| `go` | While the status line says an export is done: open its folder (of the one it names, with several) |
+| Esc | While the status line says an export failed: put it away (the one it names) |
+
+`V` then `y` copies whole rows, with tabs between the values.
+
+### The Agents tab
+
+| Keys | Do |
+| --- | --- |
+| `y` | Copy the command that connects an agent |
+| `o` | Turn the agent server on, while it is off |
+| `s` | Settings › Agents, while the server is off or no agent is here |
+| `e` | Allow agents on this connection, while their access is off |
+| `j` / `k` | Move among the agents' sessions: those here, then those elsewhere |
+| `S` | Stop the selected session, wherever it works |
+| `X` | Stop every agent here, and turn this connection's access off |
+| Enter | Show the window of the connection the selected agent works on |
+| `l` | Show the log of agents' calls, and back |
+| `L` | In the log, every connection's calls, or this one's |
+| `/` | In the log, open its filters: the search, the agent and the result. Tab moves among them, Enter or Space picks |
+| Enter | In the log, show the selected call's details, and close them |
+| `o` | In the log, open the selected call's statement in a SQL editor, read-only and not run |
+| `E` | In the log, export the calls that pass its filters, as CSV or JSON Lines |
+| Esc | Close the log's filters, and keep them, or the call's details |
+| `j` / `k` | In the log, move among the calls |
+
+### The Structure view
+
+Ctrl+L brings the keyboard to its columns, as it does to the rows.
+
+| Keys | Do |
+| --- | --- |
+| `j` `k`, Up, Down | Move by column |
+| `gl` | Use the column under the cursor as the label for foreign keys |
+| `:label` | Choose that label from a list. In it, `j` `k` move, Enter chooses and Esc closes |
+| `:label auto` | Back to the app's own pick |
+| `:label none` | No label: rows are listed by their keys alone |
+| `:label` and a column's name | Use that column |
+
+The label is the column that the table's rows are read by in the list of a
+foreign key that points at it:
+[Editing data](/tabletist/editing-data/#the-label-column) says
+what it does. A key or a column of bytes is not taken, and the status line
+says why.
+
+### The DDL view
+
+`S` (or `ddl` in a table's header) shows its definition as text, as
+[Browsing data](/tabletist/browsing-data/#ddl) says: read-only,
+with line numbers. The header says where it comes from and from which
+server, and the outline beside the text lists its parts with how much each
+holds, the part the cursor is in marked. Click a part to go to it.
+
+| Keys | Do |
+| --- | --- |
+| `j` `k`, Up, Down | Move by line |
+| `gg` `G` | The first line and the last |
+| `]]` `[[` | The next part and the one before |
+| `V` | Select whole lines from the cursor's, or end the selection |
+| `y` | Copy the selected lines, or all of the text with none selected |
+| `e` | Open the text in a new SQL editor, which runs nothing |
+| Esc | End the selection (with none, Esc does what it does elsewhere: it closes Review SQL) |
+| `R` | Read it again; after an error, try again |
+
+The status line says how many lines are selected and which line the
+cursor is on.
+
+### The row panel
+
+| Keys | Do |
+| --- | --- |
+| Enter | Open the row panel, with the keyboard on its fields. Ctrl+L goes to it too |
+| Ctrl+Shift+R | Show or hide the row panel |
+| `j` `k`, Up, Down | Move between its fields |
+| Enter, `i` | Edit the field |
+| `[` `]` | Previous and next row, while the panel shows. Where there is an error to go to, the bracket waits for the key after it: `e` goes to the error, and any other key steps the row. A key that moves then moves on from there; a key that edits, and `:`, are dropped, so the edit never lands on the row you left: press it again |
+| `za` | Fold the documents in it |
+| `l` | On a JSON field, go into its tree: there `j` `k` move by line, `gg` `G` go to the first and last, `h` `l` fold or go up and in, `za` folds the line's node, `yy` copies the line's value and `yp` its path, and Esc goes back to the field |
+| `cc`, `x`, `D`, `u` | Work on the field as they do on its cell |
+| `E` | [Export](/tabletist/browsing-data/#exporting) the panel's row alone: the float |
+| Ctrl+H | Back to the grid, on that field's cell |
+| Esc | From its fields, back to the rows. From the rows, close it |
+
+### Editing in the Omarchy look
+
+| Keys | Do |
+| --- | --- |
+| `i` | Edit the cell |
+| `cc` | Edit the cell from nothing |
+| `o`, `O` | Add a row below the cursor's row, or above it |
+| `yy` | Yank the cursor's row, and put it on the clipboard |
+| `p`, `P` | Put a copy of the yanked row below the cursor's row, or above it |
+| `dd` | Delete the row: mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
+| `3dd` | The same for the cursor's row and the two after it. Any count works, up to 1,000 rows. The cursor moves to the row after them |
+| `v`, Ctrl+V | Start a selection of cells, or a block, on the cursor's cell. The moves stretch it. The status line reads `-- VISUAL --` or `-- VISUAL BLOCK --` and its size |
+| `V` | Start a selection of rows on the cursor's row. `j`, `k` and the other moves extend it. The status line reads `-- VISUAL LINE --` and counts its rows |
+| `y` | In a selection: copy it, with tabs between the values, and leave it |
+| `gy` | [Copy as](/tabletist/browsing-data/#copying): the selection, or the cursor's row, in a format. One letter picks: `c` csv, `t` tsv, `j` json, `m` markdown, `s` sql insert, `n` column names. Ctrl+N and Ctrl+P move, Enter picks, Esc closes. In the row panel it copies the row, but not a new one. A selection past the clipboard's limit copies nothing: the line ends `E export`, the selection stays, and `E` opens the float on it in that format, to a file |
+| `d` | In a selection of rows: delete its rows, or restore them where all are marked. New rows among them are dropped |
+| Esc, or the key that started it | Leave the selection |
+| Enter, Tab, Shift+Tab | Keep the edit and move down, right or left |
+| Esc | Leave the editor and keep the edit |
+| Ctrl+C | Drop the edit |
+| Ctrl+N, Ctrl+P, Down, Up, Page Down, Page Up | Move in a foreign key cell's list |
+| Enter, Tab | In that list: set the cell to the highlighted row |
+| Esc | In that list: close it and leave the cell as it was |
+| Ctrl+L | In that list: choose the column that labels it. In the chooser, `j` `k`, Ctrl+N, Ctrl+P and the arrows move, Enter chooses and Esc closes |
+| Alt+Enter | Open the large editor. In it, Ctrl+Enter applies, Esc keeps the text, Ctrl+C drops it and Ctrl+Shift+F formats JSON |
+| `x` | Set NULL. On a column that cannot be NULL, the status line says so |
+| `D` | Set DEFAULT, where the column has a default |
+| Space | Flip a boolean cell: true, false, NULL |
+| `u` | Revert the cell |
+| `:w`, Ctrl+S | Save all pending changes |
+| `:e!` | Discard all pending changes |
+| `:diff` | Show the SQL of the pending changes |
+| `Y` | Copy that SQL, while it shows |
+| `]e`, `[e` | Next and previous error: a cell to fix, or a row a save failed on. Past the last it starts again at the first |
+| Esc | Close that SQL |
+
+A date or time cell has no key for the time of the save: type `now()`
+into it.
+
+The `:` prompt takes `w`, `e!` and `diff` on a table, the `label` lines in
+its Structure view, `ddl` from any pane, `ro` and `rw` in a SQL editor, and
+nothing else.
+
+<a class="shot" href="/tabletist/assets/images/omarchy-edit-review.webp"><img src="/tabletist/assets/images/omarchy-edit-review.webp" alt="The :diff panel above the status line, showing the statement a save will run" width="2560" height="1600" loading="lazy"></a>
+
+A save can ask you something first. Each question has its own keys:
+
+| Question | Keys |
+| --- | --- |
+| A save to production | Type the database's name, then Enter. Where the connection names no database, its own name. Esc goes back |
+| A row that changed on the server | `o` overwrite, `s` use the server's values, `k` or Esc keep mine and reload. PgUp and PgDn scroll |
+| A row that was deleted on the server | `d` discard my changes, `k` or Esc keep them pending |
+| Leaving with pending changes | `w` write, `d` discard, Esc stay |
+
+<a class="shot" href="/tabletist/assets/images/omarchy-edit-conflict.webp"><img src="/tabletist/assets/images/omarchy-edit-conflict.webp" alt="The conflict box in the Omarchy look, with a letter for each answer" width="2560" height="1600" loading="lazy"></a>
+
+### The SQL editor
+
+| Keys | Do |
+| --- | --- |
+| Ctrl+Enter | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
+| Ctrl+Shift+Enter | Run all |
+| Ctrl+C | Cancel the run, while one runs. With none running it copies |
+| Esc, Ctrl+[ | In insert mode, normal mode. In normal mode, leave the editor: the letters below are read from then on |
+| Ctrl+R | In normal mode: redo |
+| vim's keys | In normal and visual mode: moves, `d` `c` `y`, `p`, `u` and Ctrl+R, `v` and `V`, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them |
+| Ctrl+J | Give the keyboard to the results. Ctrl+K gives it back to the script |
+| `]e`, `[e` | Put the cursor where the last run's error is, while the script is the one that ran |
+| `=` | Format, with the keyboard out of the text. In normal mode, `==` formats the statement at the cursor and `gg=G` all of it |
+| Tab, Shift+Tab | Indent, outdent, in the text: at the cursor, or every line of the selection |
+| `:ro`, `:rw` | Read-only and read-write runs, from normal mode or with the keyboard out of the text |
+| `:w` | Nothing: vim's write, where the editor has nothing to write, and never writes to the database |
+| `:export`, `:export json` | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result): the float, in a format if you name one |
+| `:w ~/Downloads/query-1.csv` | Export the result's loaded rows now, in the format of the ending. `:w!` replaces a file that is there |
+| Ctrl+Space | Complete |
+| `y`; `n`, Enter or Esc | When the status line asks before a run that changes every row of a table (an `UPDATE` or a `DELETE` without `WHERE`, a `TRUNCATE`): run it; do not |
+
+<a class="shot" href="/tabletist/assets/images/omarchy-sql.webp"><img src="/tabletist/assets/images/omarchy-sql.webp" alt="A SQL editor in the Omarchy look, with its result under it and the run keys in the status line" width="2560" height="1600" loading="lazy"></a>
+
+While the completion list is open:
+
+| Keys | Do |
+| --- | --- |
+| Up, Down, Ctrl+P, Ctrl+N | Move in the list |
+| Tab | Accept |
+| Enter | Accept, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
+| Esc | Close the list |
+
+On a result, with the keyboard out of the editor:
+
+| Keys | Do |
+| --- | --- |
+| `j` `k`, `h` `l` | Move in the result |
+| `v`, Ctrl+V, `V` | Select cells, a block, or whole rows, as in a table. `y` copies the selection and Esc leaves it |
+| `gy` | [Copy as](/tabletist/browsing-data/#copying): the selection in a format |
+| `E` | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result): the float. With a selection it starts on the selected rows. In it, run again without the limit is offered where `a` (show all) is |
+| Enter | Show the selected row in the row panel |
+| Ctrl+Shift+R | Show or hide the row panel |
+| `[` `]` | Previous and next row, while the panel shows |
+
+When a read-only run refused a write, the card in Messages has its own
+letters: `e` edits the connection, and `w` allows writes in this tab or
+runs the statements again in a read-write transaction, whichever the card
+offers.
+
+Under a result the limit cut, `a` shows all of it. When the timeout
+stopped a run, `t` runs it again without one. Times read "45s", "1m" and
+"1m 30s" in this look.
+
+### The History tab
+
+| Keys | Do |
+| --- | --- |
+| `j` `k`, arrows | Move among the statements |
+| `r` | Run the selected read again, in a new SQL tab. On a write the status line says that writes open with Enter |
+| Enter | Open the selected statement in a SQL tab, a write's in a read-only one |
+| `a` | On an agent's statement: open its call in the Agents tab's log |
+| `f` | On a filter's: open its table with that filter and sort |
+| `y` | Copy the selected statement |
+| `/` | The filter line: plain words search the SQL; `source:sql`, `source:save`, `source:filter`, `source:agent`, `source:export`, `result:ok`, `result:error`, `result:cancelled` and `result:saved` choose. A token it does not know shows in red and is left out. Esc closes the line and keeps it |
+| `y`, `n` or Esc | Clear the history, or keep it, when `:history clear` asks |
+
+### Settings
+
+| Keys | Do |
+| --- | --- |
+| `j` `k` | Move |
+| `h` `l` | Change the option. On the language row: System, English, Português (Brasil), then Русский; System is there only where Tabletist has a translation of the system's language, and `R` puts it back either way |
+| Space | Toggle the option |
+| Ctrl+H, Ctrl+L | The pane before or after: General, Appearance, Editor, Keyboard, Agents, Updates |
+| Enter | On the Agents pane: show the Agents tab, Connections or the log, from the status, access or log row. On the Editor pane's keep row: show the History tab |
+| `y` | On the Agents pane: copy the command that connects Claude Code. On the Updates pane, where your package manager, Homebrew or cargo updates Tabletist: copy its command |
+| `c` | On the Updates pane: check for a newer version now |
+| `n` | On the Updates pane, while a version is offered: its release notes in `$PAGER` (`less` without one), in a terminal; where none can be started, its page in the browser |
+| `S` | On the Updates pane: skip the version offered |
+| `U` | On the Updates pane: download and install the version offered; once it is ready, restart into it; with work open, restart when it is done, or, pressed again, don't; after a download or an install that failed, download it again |
+| Ctrl+C | On the Updates pane: cancel the download |
+| Ctrl+E | Open `settings.toml` in your editor |
+| `R` | Reset the option. The agent server's switch is left as it is |
+| `D`, `n` | On the Editor pane, once keep is set to don't keep: delete the history kept, or keep it |
+| Esc | Close |
+
+### Settings › Keyboard
+
+The Keyboard pane lists the commands by group, each with the scope its
+keys work in and the keys, and changes them: the defaults are the ones in
+this section. A command marked `not built yet` has its keys kept for it, and
+they do nothing until it is built; `:keys default` marks its lines so.
+
+| Keys | Do |
+| --- | --- |
+| `j` `k` | Move |
+| `h` `l` | The group before or after |
+| Enter | Record new keys for the command |
+| `dd` | Unbind it: none of its keys does anything |
+| `R` | Put its keys back |
+| `/` | Filter the commands by name, group or keys typed (`ctrl+r`). Enter or Esc gives the keys back to the list |
+| `?` | Then press keys: list the commands they are keys of. Esc lists them all again |
+| Ctrl+E | Open `settings.toml` in your editor |
+| Esc | Close |
+
+While a command records, `press keys…` stands in its keys. A chord is
+taken at once. Letters gather into keys of several (`gd`), which end 800
+ms after the last letter or on Enter, and a line of the prompt (`:w`)
+ends on Enter; Backspace takes a letter back and Esc gives up. A command
+takes keys of the kind it has: Delete row typed letters, Toggle sidebar a
+chord, Save changes a line or a chord, and new keys of one kind leave its
+keys of the other. Super is never bound (Hyprland owns it), nor are `:`
+alone and Esc, nor vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`,
+`ctrl+r`) in an editor, nor letters that start with a digit, which is a
+count. Keys another command has offer `[s] swap` where the exchange can
+stand: that command gives up the keys and gets the ones this one had. The file beside the list shows the keys' part of
+`settings.toml` as it is.
 ::::
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/keyboard-shortcuts.md
git commit -m "Move the Omarchy keys into Keyboard shortcuts' Omarchy look section"
```

### Task 2: Your look

**Files:**
- Create: `docs/src/content/docs/your-look.md`
- Modify: `docs/src/sidebar.mjs`

- [ ] **Step 1: Write the page and list it last in Use, without the Looks group**

````diff
diff --git a/docs/src/content/docs/your-look.md b/docs/src/content/docs/your-look.md
new file mode 100644
index 00000000..6c416e5b
--- /dev/null
+++ b/docs/src/content/docs/your-look.md
@@ -0,0 +1,411 @@
+---
+title: Your look
+description: The classic look and the Omarchy look, and how Tabletist works on macOS, on Windows and on Linux, from installing it to where its files are.
+---
+
+Tabletist has two looks. The classic look is the system's own: macOS's on
+a Mac, Windows' on Windows, and on Linux macOS's with its keys written
+with Ctrl, as Windows writes them. The Omarchy look is square and
+keyboard first, with vim keys and the desktop's monospace font
+throughout. Every Linux desktop starts in the Omarchy look, and macOS and
+Windows in the classic one. **Settings › Appearance › Interface**
+switches between the two at once, on every system; in the Omarchy look
+it is the `interface` row, first in `appearance`.
+
+The look switch in the header picks which part of this page shows, and
+the keys every page writes: macOS, Windows, Linux (Classic) or Linux
+(Omarchy).:look[ Here the four parts follow one another.]{all}
+
+::::look{mac all}
+
+## The macOS look
+
+On a Mac, Tabletist has the macOS look: rounded controls, IBM Plex Sans
+for the interface and IBM Plex Mono for data.
+
+<a class="shot" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="Tabletist in its macOS look, with two connections in the bar at the top" width="2560" height="1600" loading="lazy"></a>
+
+### Install on macOS
+
+Tabletist needs macOS 11 or later. One download runs on both Apple
+Silicon and Intel. Install it with `brew install --cask tabletist`, or
+from the disk image as the
+[Download page](/tabletist/download/#macos) shows.
+
+### The window on macOS
+
+- **The title bar holds your connections.** There is no separate title:
+  the chips of the open connections sit beside the window's buttons, as
+  tabs do in Safari. In full screen the window's buttons are hidden and
+  the bar takes the whole width.
+- **A window with no tab open shows the start screen.** One line says
+  which database you are on, which server serves it and how many tables
+  and views it lists (a production connection gets its red strip there,
+  with Read-only where it is). Under it, the five tables, views and SQL
+  editors you opened last on this connection, newest first; Clear empties
+  the list. On your first visit the screen lists the largest tables
+  instead, from the database's own statistics, so nothing is queried (a
+  SQLite file lists its tables by name). Then
+  three buttons: New SQL query, Switch database and Edit connection.
+  Closing the last tab brings the screen back.
+- **A search field sits under the connection line.** Start typing
+  anywhere on the screen and what you type goes into it; the recents give
+  way to the tables and views that match, grouped, with the first picked
+  and the matched letters marked. It is the same search as Quick open
+  (:key[Mod+P]), which opens it from anywhere. :key[Up] and :key[Down] move the pick, :key[Enter]
+  opens it, :key[Alt+Enter] opens it in a new SQL editor reading its first
+  rows, and :key[Esc] clears the search and brings the recents back.
+- **Light and dark follow the system.** Tabletist changes with the
+  Appearance setting while it runs. **Settings › Appearance** can keep it
+  light or dark whatever the system says.
+- **The menu bar holds the commands.** **File**, **Edit**, **View**,
+  **Query**, **Window** and **Help** list the commands quick open runs,
+  each with its key; **Tabletist → About Tabletist** shows the version, a
+  link to the source code and the licenses of the fonts it bundles, and
+  **Tabletist → Settings…** opens Settings. **Tabletist → Check for
+  Updates…** opens Settings › Updates and asks GitHub for a newer
+  version. **Download and install** there downloads and checks it; once
+  it is ready, the start screen says so too, and **Restart now** installs
+  it, or, with work open, **Restart when done** does once that work is
+  done. **View → History** shows the
+  window's [History tab](/tabletist/sql-editor/#history), and
+  **View → Quick Open** opens quick open. A menu greys the commands that
+  do not apply now, while it is open. Its keys do what they do where you
+  are: :key[Mod+N] in the grid still adds a row, and the menu's **New
+  Connection** is a click away. Settings, New Connection, Connections,
+  Keyboard Shortcuts and View's Larger, Smaller and Actual Size work from the connection picker
+  too. Previous Tab and Next Tab show no key in the menu, and their keys
+  work all the same.
+- **The sidebar's SQL Editor button has a clock.** Its main part opens a
+  new SQL editor; the clock at its right shows the History tab, and looks
+  pressed while that tab is in front.
+- **The window has a scale, and the data a size of its own.**
+  **Settings › Appearance › Interface scale** draws everything in the
+  window larger or smaller, from 90% to 250%, on top of the Mac's own
+  display scale: text, controls, rows and spacing together, so the
+  layout keeps its shape. :key[Mod+=] and :key[Mod+-] step through the scales
+  wherever you are (also **View → Larger** and **View → Smaller**), a
+  toast says the one you reached, and :key[Mod+0] (**View → Actual Size**)
+  puts back 100%. The data, grid cells, the SQL editor and JSON, has its
+  size apart, from 11 to 16 points, which the scale multiplies, in IBM
+  Plex Mono or JetBrains Mono, which Tabletist bundles, or in a monospace
+  font installed on the Mac (Menlo, or one of your own), which the menu
+  lists after them.
+
+<a class="shot dark:sl-hidden" href="/tabletist/assets/images/macos-table-dark.webp"><img src="/tabletist/assets/images/macos-table-dark.webp" alt="The same window in the dark appearance" width="2560" height="1600" loading="lazy"></a>
+<a class="shot light:sl-hidden" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="The same window in the light appearance" width="2560" height="1600" loading="lazy"></a>
+
+Its keys are in [Keyboard shortcuts](/tabletist/keyboard-shortcuts/),
+drawn as the macOS look draws them. macOS keeps :key[Cmd+Q], :key[Cmd+W],
+:key[Cmd+H], :key[Cmd+Alt+H], :key[Cmd+M], :key[Cmd+Tab], :key[Cmd+Space],
+:key[Ctrl+Cmd+F] and :key[Cmd+,] for itself, and the copy, paste, cut, undo,
+redo and select all of every text field: none of them can be given to a
+command. macOS may keep :key[Ctrl+Space] for switching input sources;
+:key[Cmd+I] always reaches Tabletist for completion.
+
+### The Keychain
+
+A password field in the connection dialog has a **Keychain** checkbox.
+Ticked, the password is kept in your keychain under the name
+`dev.tabletist.Tabletist`. Not ticked, Tabletist asks for the password
+when you connect.
+
+<a class="shot" href="/tabletist/assets/images/macos-connection-edit.webp"><img src="/tabletist/assets/images/macos-connection-edit.webp" alt="The connection dialog, with a Keychain checkbox beside the password and beside the key's passphrase" width="2880" height="1800" loading="lazy"></a>
+
+[Read about passwords](/tabletist/connections/#passwords).
+
+### SSH agents on macOS
+
+For an SSH tunnel that signs in with your agent, Tabletist uses the agent
+`~/.ssh/config` names for the host with `IdentityAgent`, which is how
+1Password's agent is found. Without one it uses `SSH_AUTH_SOCK`.
+[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).
+
+### Files on macOS
+
+Everything Tabletist keeps is in one folder:
+
+```text
+~/Library/Application Support/dev.tabletist.Tabletist
+```
+
+It holds `settings.toml`, `connections.toml`, `known_hosts.json`, the
+`themes` folder and the logs. **Settings** shows where the settings file
+is, and **Reveal in Finder** takes you there.
+
+<a class="shot" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="The Settings window, with the path of the settings file at the bottom" width="2560" height="1600" loading="lazy"></a>
+
+[Every file is described in Files and command line](/tabletist/files-and-command-line/).
+
+::::
+
+::::look{win all}
+
+## The Windows look
+
+On Windows, Tabletist has the classic look in the Windows manner: Inter
+for the interface and for the grid, Windows' own title bar, and a menu
+bar.
+
+### Install on Windows
+
+The installer, `tabletist-v<version>-x86_64-pc-windows-msvc-setup.exe`
+(or the `aarch64` one on an ARM PC), installs Tabletist for you alone,
+in `%LOCALAPPDATA%\Programs\Tabletist`, and needs no administrator
+rights. The `.zip` runs from any folder you extract it to. The
+[Download page](/tabletist/download/#windows) has both.
+
+Tabletist does not install its own updates on Windows: **Settings ›
+Updates** says when there is a newer version, with a link to its release
+on GitHub. Run the new setup program, or extract the new `.zip` in place
+of the old folder.
+
+### The window on Windows
+
+- **The title bar is Windows' own.** Under it, the bar of the open
+  connections' chips moves the window when you drag it, and a
+  double-click maximizes or restores it. The title bar is drawn light or
+  dark with the window.
+- **A window with no tab open shows the start screen**: the database you
+  are on, the tables, views and SQL editors you opened last on this
+  connection, and New SQL query, Switch database and Edit connection.
+  What you type goes into its search field, the same search as quick
+  open (:key[Mod+P]), which opens it from anywhere.
+- **Light and dark follow Windows.** Tabletist changes with Windows' app
+  mode while it runs. **Settings › Appearance** can keep it light or dark
+  whatever Windows says.
+- **The menu bar holds the commands.** **File**, **Edit**, **View**,
+  **Query**, **Window** and **Help** list the commands quick open runs,
+  each with its key, and :key[Alt] with a menu's underlined letter opens
+  it. **File** ends with **Settings…** and **Exit**; **Help** has
+  **Keyboard Shortcuts**, **Check for Updates…** and **About Tabletist**;
+  **View** has **History**, **Quick Open**, **Agents**, **Larger**,
+  **Smaller** and **Actual Size**. A command that does not apply now is
+  greyed.
+- **The window has a scale, and the data a size of its own.**
+  **Settings › Appearance › Interface scale** draws everything in the
+  window larger or smaller, from 90% to 250%, on top of Windows' own
+  display scale. :key[Mod+=] and :key[Mod+-] step through the scales
+  (also **View › Larger** and **View › Smaller**), and :key[Mod+0]
+  (**View › Actual Size**) puts back 100%. The data, grid cells, the SQL
+  editor and JSON, has its size apart, from 11 to 16 points, which the
+  scale multiplies; on Windows the grid is drawn in Inter, so **Data
+  font** sets only the size.
+
+Its keys are in [Keyboard shortcuts](/tabletist/keyboard-shortcuts/),
+drawn as the Windows look draws them.
+
+### Credential Manager
+
+A password field in the connection dialog has a **Keyring** checkbox.
+Ticked, the password is kept in Windows' Credential Manager, under a
+name that ends `dev.tabletist.Tabletist`. Not ticked, Tabletist asks for
+the password when you connect.
+[Read about passwords](/tabletist/connections/#passwords).
+
+### SSH agents on Windows
+
+For an SSH tunnel that signs in with your agent, Tabletist uses the agent
+`~/.ssh/config` names for the host with `IdentityAgent`, a named pipe.
+Without one it uses Windows' OpenSSH agent
+(`\\.\pipe\openssh-ssh-agent`), then Pageant. A `ProxyCommand`'s program
+is started with no shell in between, as Windows' own `ssh` does.
+[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).
+
+### Files on Windows
+
+Tabletist keeps its settings in one folder and its state in another:
+
+```text
+%APPDATA%\tabletist\Tabletist\config
+%LOCALAPPDATA%\tabletist\Tabletist\data
+```
+
+The first holds `settings.toml`, `connections.toml`, `known_hosts.json`
+and the `themes` folder; the second the logs, the history and
+`mcp.pipe`, the name of the pipe agents reach the app by. **Settings**
+shows where the settings file is, and **Show in Explorer** takes you
+there.
+
+[Every file is described in Files and command line](/tabletist/files-and-command-line/).
+
+::::
+
+::::look{linux all}
+
+## The classic look on Linux
+
+On Linux, the classic look is the macOS look's window with Windows' keys:
+rounded controls, IBM Plex Sans for the interface and IBM Plex Mono for
+data, and every key written with Ctrl, as Windows writes it. Every Linux
+desktop starts in the Omarchy look: **Settings › Appearance › Interface**
+switches to the classic look at once, and `settings.toml` keeps the
+choice:
+
+```toml
+[appearance]
+look = "classic"
+```
+
+### Install on Linux
+
+The AppImage runs without installing anything, and the release archive
+installs `tabletist` with an entry in the app launcher; Homebrew builds
+it too. The [Download page](/tabletist/download/#linux) has each. The
+AppImage, and `tabletist` run from the unpacked archive's folder,
+install a newer version themselves with **Download and install** in
+**Settings › Updates**.
+
+### The window on Linux
+
+- **The frame is the desktop's.** Under it, the bar of the open
+  connections' chips moves the window when you drag it, and a
+  double-click maximizes or restores it.
+- **There is no menu bar.** Quick open (:key[Mod+P]) runs the commands:
+  type `>` first to list them alone, and, with a word after it, the
+  settings. :key[Mod+,] opens Settings, and :key[?] lists the keys where
+  no text field has the keyboard.
+- **A window with no tab open shows the start screen**: the database you
+  are on, the tables, views and SQL editors you opened last on this
+  connection, and New SQL query, Switch database and Edit connection.
+  What you type goes into its search field, the same search as quick
+  open.
+- **Light or dark** is **Settings › Appearance**'s choice.
+- **The window has a scale, and the data a size of its own.**
+  **Settings › Appearance › Interface scale** draws everything in the
+  window larger or smaller, from 90% to 250%. :key[Mod+=] and :key[Mod+-]
+  step through the scales, and :key[Mod+0] puts back 100%. The data, grid
+  cells, the SQL editor and JSON, has its size apart, from 11 to 16
+  points, which the scale multiplies, in IBM Plex Mono or JetBrains Mono,
+  which Tabletist bundles.
+- **An export's toast says Show in folder**, and a file is saved through
+  the desktop's save panel.
+
+Its keys are Windows' keys:
+[Keyboard shortcuts](/tabletist/keyboard-shortcuts/) draws them for this
+look, and the keys the system keeps are the ones Windows keeps. In
+`settings.toml`, a key written with `cmd` is Ctrl here.
+
+### The Secret Service
+
+A password field in the connection dialog has a **Keyring** checkbox.
+Ticked, the password is kept by the Secret Service (GNOME Keyring,
+KWallet) under `dev.tabletist.Tabletist`. Not ticked, Tabletist asks for
+the password when you connect.
+[Read about passwords](/tabletist/connections/#passwords).
+
+### SSH agents on Linux
+
+For an SSH tunnel that signs in with your agent, Tabletist uses the agent
+`~/.ssh/config` names for the host with `IdentityAgent`, which is how
+1Password's agent is found. Without one it uses `SSH_AUTH_SOCK`.
+[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).
+
+### Files on Linux
+
+Tabletist keeps its settings in one folder and its state in another:
+
+```text
+~/.config/tabletist
+~/.local/state/tabletist
+```
+
+`XDG_CONFIG_HOME` and `XDG_STATE_HOME` move them. The first holds
+`settings.toml`, `connections.toml`, `known_hosts.json` and the `themes`
+folder; the second the logs and the history. **Settings** shows where
+the settings file is, and **Show in folder** takes you there.
+
+[Every file is described in Files and command line](/tabletist/files-and-command-line/).
+
+::::
+
+::::look{omarchy all}
+
+## The Omarchy look
+
+On Linux, Tabletist takes the Omarchy look: square corners, the keyboard
+first, vim keys, and the desktop's monospace font throughout.
+
+<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Tabletist in its Omarchy look: a table filtered with a WHERE line, a row open beside it, and key hints along the bottom" width="2880" height="1800" loading="lazy"></a>
+
+Its keys, grouped by where they work, are in
+[Keyboard shortcuts](/tabletist/keyboard-shortcuts/#the-omarchy-look).
+
+### Themes
+
+On Omarchy, Tabletist follows the current theme and recolors when you
+switch themes, while it runs. On another Linux desktop it follows the
+system's light or dark setting.
+
+Tabletist maps an Omarchy theme onto its own palette with a template. The
+one it ships is
+[`contrib/omarchy/tabletist.json.tpl`](https://github.com/igor-alexandrov/tabletist/blob/main/contrib/omarchy/tabletist.json.tpl)
+in the source; a `tabletist.json.tpl` of your own in
+`~/.config/omarchy/themed` is used instead.
+
+#### Pinning a theme
+
+**Settings › Appearance** shows the theme drawn now and the palette it
+gave. `l` on the theme row pins the theme Omarchy shows: Tabletist keeps
+it when you switch Omarchy's theme, and `h` follows Omarchy again.
+
+A theme can also be pinned in `settings.toml`, by the name of an Omarchy
+theme, yours or one Omarchy ships:
+
+```toml
+[appearance]
+theme = "Tokyo Night"
+```
+
+#### Your own colors
+
+A palette file in the `themes` folder of Tabletist's settings folder can
+replace the desktop's colors. Pin it by its file's name:
+
+```toml
+[appearance]
+theme = "my-theme.json"
+```
+
+A name alone (`"my-theme"`) is an Omarchy theme's first, and the
+palette's only where no Omarchy theme has it. A file or an Omarchy
+theme's folder anywhere is pinned by its path, starting with `/` or `~/`:
+
+```toml
+[appearance]
+theme = "~/themes/my-theme.json"
+```
+
+A pin that cannot be found or read is told in the status line once a
+connection is open, and on the theme row of Settings › Appearance, and
+Tabletist follows the desktop instead. The folder and the file are described in
+[Files and command line](/tabletist/files-and-command-line/).
+
+### The Settings screen
+
+:key[Ctrl+,] opens Settings. In the Omarchy look it is a full screen with
+`settings.toml` shown beside the options. Edits made to the file in your
+editor are applied while Tabletist runs.
+
+#### The font and its size
+
+Tabletist draws in the desktop's monospace font, as fontconfig resolves
+it (`omarchy font set` changes it), and **Settings › Appearance** names the
+font drawn. Another font is named in `settings.toml` by its fontconfig
+name; one fontconfig does not have is drawn as the system's monospace,
+and the font row says so:
+
+```toml
+[appearance]
+font = "Fira Code"
+font_size = 15
+```
+
+The size, 9 to 32, sizes the whole window, as a terminal's font size
+does: rows and panes grow with it. `h` and `l` on the size row change it,
+and so do :key[Ctrl+=] and :key[Ctrl+-] anywhere in the window, which the status line
+says for 4 seconds; :key[Ctrl+0], or `R` on the row, puts back 13.
+
+<a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look: the options on the left and settings.toml on the right" width="2880" height="1800" loading="lazy"></a>
+
+::::
diff --git a/docs/src/sidebar.mjs b/docs/src/sidebar.mjs
index 42fd131c..72471b0b 100644
--- a/docs/src/sidebar.mjs
+++ b/docs/src/sidebar.mjs
@@ -8,11 +8,7 @@ export const sidebar = [
 	},
 	{
 		label: 'Use',
-		items: ['browsing-data', 'editing-data', 'editing-files', 'sql-editor', 'agents'],
-	},
-	{
-		label: 'Looks',
-		items: ['omarchy', 'omarchy-keys', 'macos'],
+		items: ['browsing-data', 'editing-data', 'editing-files', 'sql-editor', 'agents', 'your-look'],
 	},
 	{
 		label: 'Reference',
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 25 pages`.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/your-look.md docs/src/sidebar.mjs
git commit -m "Add Your look, one page for the four looks, in place of the Looks group"
```

### Task 3: Old addresses and links

**Files:**
- Modify: `omarchy.md`, `omarchy-keys.md`, `macos.md`, `docs/src/moved.json`, `editing-data.md`, `browsing-data.md`, `agents.md`, `what-is-tabletist.md`, `index.mdx`, `AGENTS.md`

- [ ] **Step 1: Short pages, moved anchors, links**

````diff
diff --git a/AGENTS.md b/AGENTS.md
index 1e6903e7..6df71874 100644
--- a/AGENTS.md
+++ b/AGENTS.md
@@ -197,10 +197,12 @@ uses 24).
   tag must be closed (`<img ... />`). Each page's front matter needs a
   `title` and a `description`: `llms.txt` lists them, and the build fails
   without one. The keys are `BINDINGS` in
-  `crates/tabletist-core/src/keymap.rs`: `keyboard-shortcuts.md` follows its
-  macOS column, written for macOS and Windows together, `macos.md` writes
-  that column with Cmd, and `omarchy-keys.md` writes the Omarchy column, the
-  keys of its dialogs too. The settings pages (`settings-window.md`,
+  `crates/tabletist-core/src/keymap.rs`: `keyboard-shortcuts.md` holds
+  every look's keys, its macOS column written for the classic looks
+  together, and the Omarchy column, the keys of its dialogs too, in its
+  Omarchy look section. `your-look.md` holds each look's own window,
+  install, keyring and files, a part per look; `omarchy.md`,
+  `omarchy-keys.md` and `macos.md` only say where their text went. The settings pages (`settings-window.md`,
   `settings-file.md`, `connections-file.md`, `files-and-command-line.md`
   and `administrator-policy.md`) follow
   `crates/tabletist-core/src/settings.rs` and
@@ -226,7 +228,7 @@ uses 24).
   (the Bookshop data, never a real project's). Where `name-dark.webp` sits
   beside `name.webp`, the site shows it in dark mode by itself
   (`docs/src/markdown/shots.mjs`): a page names the light one only. A
-  link whose class is more than `shot` is left alone, as on `macos.md`,
+  link whose class is more than `shot` is left alone, as on `your-look.md`,
   which shows the other appearance than the reader's on purpose.
 - Page titles and headings are in sentence case ("Browsing data"); a menu
   item quoted from the app keeps its own capitals.
diff --git a/docs/src/content/docs/agents.md b/docs/src/content/docs/agents.md
index 7aee870d..9055e66f 100644
--- a/docs/src/content/docs/agents.md
+++ b/docs/src/content/docs/agents.md
@@ -323,4 +323,4 @@ Agents cannot change Tabletist's files through MCP. A program that edits
 until you answer: see
 [The connections file](/tabletist/connections-file/#agent-access-changed-outside-tabletist).
 
-:look[The Omarchy look's keys for the Agents tab and the Settings screen are in [Omarchy keys](/tabletist/omarchy-keys/#the-agents-tab).]{omarchy all}
+:look[The Omarchy look's keys for the Agents tab and the Settings screen are in [Keyboard shortcuts](/tabletist/keyboard-shortcuts/#the-agents-tab).]{omarchy all}
diff --git a/docs/src/content/docs/browsing-data.md b/docs/src/content/docs/browsing-data.md
index c256eab0..faa10316 100644
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -135,7 +135,7 @@ what the label does.
 :::
 
 No cell is edited and nothing is written to the database, so this works on
-a read-only connection. :look[The Omarchy look does the same with `gl` and the `:label` lines of [its Structure view](/tabletist/omarchy-keys/#the-structure-view).]{omarchy all}
+a read-only connection. :look[The Omarchy look does the same with `gl` and the `:label` lines of [its Structure view](/tabletist/keyboard-shortcuts/#the-structure-view).]{omarchy all}
 
 ## DDL
 
diff --git a/docs/src/content/docs/editing-data.md b/docs/src/content/docs/editing-data.md
index 1d063090..fcaa8497 100644
--- a/docs/src/content/docs/editing-data.md
+++ b/docs/src/content/docs/editing-data.md
@@ -16,7 +16,7 @@ connection are edited the same way; what a save writes to the file is in
 
 ## Change a value
 
-:look[Select a cell and press Enter or F2, double-click it, or simply start typing. Tab moves to the next cell and keeps your change. In the Omarchy look `i` edits the cell, and its other keys are [its own](/tabletist/omarchy-keys/#editing).]{all}:look[Select a cell and press :key[Enter] or :key[F2], double-click it, or simply start typing. :key[Tab] moves to the next cell and keeps your change.]{mac win linux}:look[`i` edits the cell, and :key[Tab] moves to the next cell and keeps your change. The other keys are [the Omarchy look's own](/tabletist/omarchy-keys/#editing).]{omarchy}
+:look[Select a cell and press Enter or F2, double-click it, or simply start typing. Tab moves to the next cell and keeps your change. In the Omarchy look `i` edits the cell, and its other keys are [its own](/tabletist/keyboard-shortcuts/#editing-in-the-omarchy-look).]{all}:look[Select a cell and press :key[Enter] or :key[F2], double-click it, or simply start typing. :key[Tab] moves to the next cell and keeps your change.]{mac win linux}:look[`i` edits the cell, and :key[Tab] moves to the next cell and keeps your change. The other keys are [the Omarchy look's own](/tabletist/keyboard-shortcuts/#editing-in-the-omarchy-look).]{omarchy}
 
 Switching to another app leaves the editor open with what you typed, and
 you go on typing when you are back.
@@ -49,7 +49,7 @@ reach the row panel's fields, or double-click the value there.
 Set NULL on a column that cannot be NULL does nothing, and the cell says
 why. Pressed on a field of the row panel, the field says it.
 
-:look[The Omarchy look uses vim keys for these. They are in [Omarchy keys](/tabletist/omarchy-keys/#editing).]{all}:look[`x` sets the value to NULL and `D` to the column's DEFAULT, :key[Space] flips a boolean, `u` puts the cell back as it was, and :key[Ctrl+C] leaves the editor without the change. The rest are in [Omarchy keys](/tabletist/omarchy-keys/#editing).]{omarchy}
+:look[The Omarchy look uses vim keys for these. They are in [Keyboard shortcuts](/tabletist/keyboard-shortcuts/#editing-in-the-omarchy-look).]{all}:look[`x` sets the value to NULL and `D` to the column's DEFAULT, :key[Space] flips a boolean, `u` puts the cell back as it was, and :key[Ctrl+C] leaves the editor without the change. The rest are in [Omarchy keys](/tabletist/keyboard-shortcuts/#editing-in-the-omarchy-look).]{omarchy}
 
 What you type is checked against the column's type before anything is
 sent: numbers and their ranges, booleans, enum values, the maximum length,
diff --git a/docs/src/content/docs/index.mdx b/docs/src/content/docs/index.mdx
index 92479135..9abc6695 100644
--- a/docs/src/content/docs/index.mdx
+++ b/docs/src/content/docs/index.mdx
@@ -65,8 +65,8 @@ system can have the other look too: **Settings › Appearance › Interface**
 switches between the classic look and the Omarchy one at once, and
 **Settings › General › Language** between English, Português (Brasil)
 and Русский.
-Read about [the Omarchy look](/tabletist/omarchy/) and
-[Tabletist on macOS](/tabletist/macos/).
+[Your look](/tabletist/your-look/) says how each look works on its
+system.
 
 <a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Tabletist in its Omarchy look: the same table in a dark, square, keyboard-first layout with key hints along the bottom" width="2880" height="1800" loading="lazy" /></a>
 
diff --git a/docs/src/content/docs/macos.md b/docs/src/content/docs/macos.md
index 1a121b26..afefc269 100644
--- a/docs/src/content/docs/macos.md
+++ b/docs/src/content/docs/macos.md
@@ -1,327 +1,13 @@
 ---
 title: Tabletist on macOS
-description: How Tabletist looks and works on a Mac, the keys of the macOS look, the Keychain, and where its files are.
+description: Where installing Tabletist on a Mac, its window, the Keychain, its files and the keys of the macOS look are described now.
+pagefind: false
 ---
 
-On a Mac, Tabletist has the macOS look: rounded controls, IBM Plex Sans
-for the interface and IBM Plex Mono for data. **Settings › Appearance ›
-Interface**, beside the theme, switches to
-[the Omarchy look](/tabletist/omarchy/) and back, at once.
+What used to be this page is in two others now:
 
-<a class="shot" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="Tabletist in its macOS look, with two connections in the bar at the top" width="2560" height="1600" loading="lazy"></a>
-
-## Install
-
-Tabletist needs macOS 11 or later. One download runs on both Apple
-Silicon and Intel. Install it with `brew install --cask tabletist`, or
-from the disk image as the
-[Download page](/tabletist/download/#macos) shows.
-
-## The window
-
-- **The title bar holds your connections.** There is no separate title:
-  the chips of the open connections sit beside the window's buttons, as
-  tabs do in Safari. In full screen the window's buttons are hidden and
-  the bar takes the whole width.
-- **A window with no tab open shows the start screen.** One line says
-  which database you are on, which server serves it and how many tables
-  and views it lists (a production connection gets its red strip there,
-  with Read-only where it is). Under it, the five tables, views and SQL
-  editors you opened last on this connection, newest first; Clear empties
-  the list. On your first visit the screen lists the largest tables
-  instead, from the database's own statistics, so nothing is queried (a
-  SQLite file lists its tables by name). Then
-  three buttons: New SQL query, Switch database and Edit connection.
-  Closing the last tab brings the screen back.
-- **A search field sits under the connection line.** Start typing
-  anywhere on the screen and what you type goes into it; the recents give
-  way to the tables and views that match, grouped, with the first picked
-  and the matched letters marked. It is the same search as Quick open
-  (Cmd+P), which opens it from anywhere. Up and Down move the pick, Return
-  opens it, Option+Return opens it in a new SQL editor reading its first
-  rows, and Esc clears the search and brings the recents back.
-- **Light and dark follow the system.** Tabletist changes with the
-  Appearance setting while it runs. **Settings › Appearance** can keep it
-  light or dark whatever the system says.
-- **The menu bar holds the commands.** **File**, **Edit**, **View**,
-  **Query**, **Window** and **Help** list the commands quick open runs,
-  each with its key; **Tabletist → About Tabletist** shows the version, a
-  link to the source code and the licenses of the fonts it bundles, and
-  **Tabletist → Settings…** opens Settings. **Tabletist → Check for
-  Updates…** opens Settings › Updates and asks GitHub for a newer
-  version. **Download and install** there downloads and checks it; once
-  it is ready, the start screen says so too, and **Restart now** installs
-  it, or, with work open, **Restart when done** does once that work is
-  done. **View → History** shows the
-  window's [History tab](/tabletist/sql-editor/#history), and
-  **View → Quick Open** opens quick open. A menu greys the commands that
-  do not apply now, while it is open. Its keys do what they do where you
-  are: Cmd+N in the grid still adds a row, and the menu's **New
-  Connection** is a click away. Settings, New Connection, Connections,
-  Keyboard Shortcuts and View's Larger, Smaller and Actual Size work from the connection picker
-  too. Previous Tab and Next Tab show no key in the menu, and their keys
-  work all the same.
-- **The sidebar's SQL Editor button has a clock.** Its main part opens a
-  new SQL editor; the clock at its right shows the History tab, and looks
-  pressed while that tab is in front.
-- **The window has a scale, and the data a size of its own.**
-  **Settings › Appearance › Interface scale** draws everything in the
-  window larger or smaller, from 90% to 250%, on top of the Mac's own
-  display scale: text, controls, rows and spacing together, so the
-  layout keeps its shape. Cmd+= and Cmd+- step through the scales
-  wherever you are (also **View → Larger** and **View → Smaller**), a
-  toast says the one you reached, and Cmd+0 (**View → Actual Size**)
-  puts back 100%. The data, grid cells, the SQL editor and JSON, has its
-  size apart, from 11 to 16 points, which the scale multiplies, in IBM
-  Plex Mono or JetBrains Mono, which Tabletist bundles, or in a monospace
-  font installed on the Mac (Menlo, or one of your own), which the menu
-  lists after them.
-
-<a class="shot dark:sl-hidden" href="/tabletist/assets/images/macos-table-dark.webp"><img src="/tabletist/assets/images/macos-table-dark.webp" alt="The same window in the dark appearance" width="2560" height="1600" loading="lazy"></a>
-<a class="shot light:sl-hidden" href="/tabletist/assets/images/macos-table.webp"><img src="/tabletist/assets/images/macos-table.webp" alt="The same window in the light appearance" width="2560" height="1600" loading="lazy"></a>
-
-## The keyboard
-
-This page lists the keys of the macOS look, grouped by where they work.
-The app's own list (`?`) is shorter: it leaves out the keys of the
-dialogs and of the lists that open in an editor.
-
-Keys written with Ctrl are the Control key, not Cmd. Backspace is the key
-a Mac keyboard labels Delete.
-
-The left end of the status bar names the part of the window your keys go
-to: Tables, Data, Structure, DDL, SQL editor, Results, Row panel, Agents or
-Start. It follows a click, F6 or a key alike, and shows nothing while a
-dialog is open.
-
-These are the defaults. **Settings › Keyboard** changes any key that is
-not dimmed there:
-[Changing a key](/tabletist/keyboard-shortcuts/#changing-a-key).
-macOS keeps Cmd+Q, Cmd+W, Cmd+H, Cmd+Option+H, Cmd+M, Cmd+Tab, Cmd+Space,
-Ctrl+Cmd+F and Cmd+, for itself, and the copy, paste, cut, undo, redo and
-select all of every text field (Cmd+C, Cmd+V, Cmd+X, Cmd+Z, Cmd+Shift+Z,
-Cmd+A): none of them can be given to a command.
-
-### Everywhere
-
-| Keys | Do |
-| --- | --- |
-| Cmd+O | Open the connection picker |
-| Cmd+1 to 9, Ctrl+Tab, Ctrl+Shift+Tab | Switch connection |
-| Cmd+Shift+W | Close the connection |
-| Cmd+P | Quick open |
-| Cmd+T | New SQL editor |
-| Cmd+Shift+[ and ] | Previous and next tab |
-| Cmd+W | Close the tab |
-| Cmd+B | Show or hide the sidebar |
-| Cmd+Option+A | Show the Agents tab |
-| Cmd+Y | Show the History tab. Not while you type in a text field, where it is redo |
-| F6, Shift+F6 | Next and previous part of the window |
-| Cmd+, | Settings |
-| Cmd+Shift+' | Move the keyboard to the newest [export's toast](/tabletist/browsing-data/#exporting). Tab goes round every toast's buttons, Esc gives the keyboard back |
-| Cmd+=, Cmd+-, Cmd+0 | The interface scale a step larger, a step smaller, or back to 100% |
-| `?` | The list of keys. Type to search it by name, group or keys (`cmd+r`, `⌘R`), or press keys to list the commands they are keys of. Esc clears the search, then closes |
-
-### Quick open
-
-Quick open floats over the window, from anywhere in it: the rows, the
-SQL editor, the start screen or the Agents tab. The sidebar's "Find any
-object…" field and View › Quick Open in the menu bar open it too. With
-nothing typed it lists what the start screen lists (what you opened
-lately), then four commands: New SQL query, Switch database (where the
-server has another), Agents and History. Typing lists the tables and
-then the views that match, three of each and a row that shows the rest,
-then the commands and the settings whose names match, three and a row
-that shows the rest. The best matches come first: the whole name, then
-its start, then the starts of its words (`bc` finds `book_covers`), then
-any run of its letters; what you opened lately comes first among equals. Nothing is asked of the
-database while you type. The chip beside the field says what is
-searched; Tab searches every open connection, each under its name.
-
-Start with `>` to list the commands alone: those of the window, such as
-Reload schema, Close connection or Hide sidebar, and those of the tab in
-front, such as Close tab, Save changes, Run all or Format SQL. A command
-is listed only where it can do something now, with its key beside it
-where the window has one. Typing after `>` finds the settings too, each
-by where it is (`Settings › General › Restore tabs and filters`):
-Return opens Settings at that row, with its control ready for the
-keyboard.
-
-| Keys | Do |
-| --- | --- |
-| Cmd+P | Open it. While it is open, select what is typed |
-| Up, Down | Move in the list |
-| Return | Open the one picked, or show its tab where it has one |
-| Option+Return | Open a new SQL editor reading its first rows |
-| Tab | Search every open connection, or this one again |
-| `>` | Typed first: list the commands alone (and, with a word after it, the settings) |
-| Cmd+Shift+E | [Export](/tabletist/browsing-data/#exporting) the table or view picked: it opens, with the export over it |
-| Esc | Close |
-
-### The picker
-
-| Keys | Do |
-| --- | --- |
-| Arrows | Move |
-| Cmd+Up, Cmd+Down | The first and the last connection |
-| Return | Connect, or show the connection if it is open already |
-| Shift+Return | Open one more window of it |
-| Cmd+N | New connection |
-| Cmd+E | Edit |
-| Cmd+D | Duplicate |
-| Cmd+Backspace | Delete, once you say so. Esc keeps the connection |
-| Esc | Cancel connecting |
-
-### The connection dialog
-
-| Keys | Do |
-| --- | --- |
-| Cmd+T | Test |
-| Cmd+S | Save |
-| Cmd+Return | Save and connect |
-| Backspace, Forward Delete | In the empty Password field: forget the saved password |
-| Up, Down | In Add table…'s or Add column…'s list: move. Return adds the one chosen, or in Add column…'s puts a table chosen in the field for its columns, and Esc closes the field |
-| Esc | Cancel |
-
-### The sidebar
-
-| Keys | Do |
-| --- | --- |
-| Arrows, Home, End | Move |
-| Cmd+Up, Cmd+Down | The top and the bottom, as Home and End |
-| Return | Open the table or view |
-| Cmd+R | Reload the list |
-| Right-click | A table's or view's menu: Open, Structure, DDL, Copy name, Export… |
-
-### A table
-
-| Keys | Do |
-| --- | --- |
-| Arrows, Page Up, Page Down, Home, End | Move in the grid |
-| Cmd+Up, Cmd+Down | First and last row, as Home and End |
-| Cmd+Left, Cmd+Right | First and last column |
-| Cmd+Option+Left and Right | Previous and next page |
-| Cmd+F | Filter bar |
-| Cmd+C | Copy the selection, or the cell |
-| Cmd+Shift+C | Copy the selected rows |
-| Cmd+Option+C | [Copy as](/tabletist/browsing-data/#copying): the selection in a format, one letter each |
-| Cmd+Shift+E | [Export](/tabletist/browsing-data/#exporting) the table, or the one selected in the sidebar. With a selection it starts on the selected rows, and a block on its columns. On the row panel, its row alone |
-| Shift+arrows, Shift-click, drag | Select cells |
-| Click a row's number | Select the row. Shift-click selects through to another, Cmd-click adds or takes out one |
-| Shift+Space | Select the rows of the selected cells |
-| Cmd+A | Select every row loaded |
-| Cmd+R | Reload |
-| Cmd+. | Cancel the running query |
-| Cmd+I | Open the row panel, with the keyboard on its fields. Esc goes back to the rows |
-| Cmd+Shift+R | Show or hide the row panel |
-| Ctrl+Cmd+1, 2, 3 | Show the rows, the structure, the DDL |
-
-In its Structure view:
-
-| Keys | Do |
-| --- | --- |
-| Cmd+L | Choose the column that labels the table's rows for foreign keys |
-| Up, Down | Move by column |
-| Cmd+Option+L | Use the column under the cursor as that label |
-
-The last two work with the keyboard on the view's columns: click a
-column's line, or come to them with Tab or F6.
-
-In its DDL view:
-
-| Keys | Do |
-| --- | --- |
-| Cmd+Shift+C | Copy the DDL: the selected text, or all of it |
-| Option+Return | Open the DDL in a new SQL editor |
-
-### Editing
-
-| Keys | Do |
-| --- | --- |
-| Return, F2 | Edit the cell. Typing on a selected cell starts an edit too, and so does a double-click |
-| Cmd+N | Add a row, at the top of the grid |
-| Down | On the table's last row, on its last page: add a row below it |
-| Cmd+D | Duplicate the selected rows, as new rows at the top of the grid |
-| Backspace, Forward Delete | Delete the row: mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
-| Shift+Up, Shift+Down | Select cells across the rows above or below. Backspace then deletes their rows |
-| Return, Tab, Shift+Tab | Keep the edit and move down, right or left |
-| Esc | Cancel the edit |
-| Cmd+L | In a foreign key cell's list: choose the column that labels it. In the chooser, Up and Down move, Return chooses and Esc closes |
-| Option+Return | Open the large editor. In it, Cmd+Return applies and Esc cancels |
-| Cmd+Backspace | Set NULL |
-| Cmd+' | Set DEFAULT, where the column has a default |
-| Space | Flip a boolean cell: true, false, NULL |
-| Cmd+Z | Revert the cell |
-| Cmd+S | Save all pending changes |
-| Cmd+Option+Backspace | Discard all pending changes |
-| Esc | With no cell being edited: discard all pending changes, asking first |
-| Cmd+Shift+D | Show or hide the SQL of the pending changes |
-| Cmd+Option+Down, Cmd+Option+Up | Next and previous error: a cell to fix, or a row a save failed on. Past the last it starts again at the first |
-
-### The SQL editor
-
-| Keys | Do |
-| --- | --- |
-| Cmd+Return | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
-| Cmd+Shift+Return | Run all |
-| Cmd+. | Cancel the run |
-| Cmd+Shift+F | Format |
-| Tab, Shift+Tab | Indent, outdent: at the cursor, or every line of the selection |
-| Cmd+Shift+M | Switch between read-only and read-write runs |
-| Cmd+Option+C | [Copy as](/tabletist/browsing-data/#copying): the cells picked in the result, in a format |
-| Cmd+Shift+E | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result), from the script or its rows. With a selection it starts on the selected rows |
-| Cmd+Option+Down, Cmd+Option+Up | Put the cursor where the last run's error is, while the script is the one that ran |
-| Cmd+I, Ctrl+Space | Complete |
-| Esc, Return | Cancel, when a run that changes every row of a table asks first. Return runs only from Run anyway, with the keyboard on it |
-
-While the completion list is open, Up and Down move in it, Tab accepts
-and Esc closes it. Return accepts too, except when it stays a line break:
-[the SQL editor guide says when](/tabletist/sql-editor/#completion).
-
-macOS may keep Ctrl+Space for switching input sources. Cmd+I always
-reaches Tabletist.
-
-### The History tab
-
-| Keys | Do |
-| --- | --- |
-| Up, Down | Move among the statements |
-| Cmd+Return | Run the selected read again, in a new SQL editor |
-| Cmd+C | Copy the selected statement |
-| Cmd+F | Search the statements |
-| Cmd+Option+A | On an agent's statement: show its call in the Agents Log |
-| Esc | Keep the history, when Clear history… asks |
-
-## The Keychain
-
-A password field in the connection dialog has a **Keychain** checkbox.
-Ticked, the password is kept in your keychain under the name
-`dev.tabletist.Tabletist`. Not ticked, Tabletist asks for the password
-when you connect.
-
-<a class="shot" href="/tabletist/assets/images/macos-connection-edit.webp"><img src="/tabletist/assets/images/macos-connection-edit.webp" alt="The connection dialog, with a Keychain checkbox beside the password and beside the key's passphrase" width="2880" height="1800" loading="lazy"></a>
-
-[Read about passwords](/tabletist/connections/#passwords).
-
-## SSH agents
-
-For an SSH tunnel that signs in with your agent, Tabletist uses the agent
-`~/.ssh/config` names for the host with `IdentityAgent`, which is how
-1Password's agent is found. Without one it uses `SSH_AUTH_SOCK`.
-[Read about SSH tunnels](/tabletist/connections/#ssh-tunnels).
-
-## Files
-
-Everything Tabletist keeps is in one folder:
-
-```text
-~/Library/Application Support/dev.tabletist.Tabletist
-```
-
-It holds `settings.toml`, `connections.toml`, `known_hosts.json`, the
-`themes` folder and the logs. **Settings** shows where the settings file
-is, and **Reveal in Finder** takes you there.
-
-<a class="shot" href="/tabletist/assets/images/macos-settings.webp"><img src="/tabletist/assets/images/macos-settings.webp" alt="The Settings window, with the path of the settings file at the bottom" width="2560" height="1600" loading="lazy"></a>
-
-[Every file is described in Files and command line](/tabletist/files-and-command-line/).
+- [Your look](/tabletist/your-look/#the-macos-look), with macOS chosen
+  in the header: installing it, the window, the Keychain, SSH agents and
+  where its files are.
+- [Keyboard shortcuts](/tabletist/keyboard-shortcuts/), with macOS
+  chosen: its keys, drawn as the macOS look draws them.
diff --git a/docs/src/content/docs/omarchy-keys.md b/docs/src/content/docs/omarchy-keys.md
index d8b197f5..045e5630 100644
--- a/docs/src/content/docs/omarchy-keys.md
+++ b/docs/src/content/docs/omarchy-keys.md
@@ -1,437 +1,9 @@
 ---
 title: Omarchy keys
-description: Every key of the Omarchy look, grouped by where it works, from the picker and the sidebar to the SQL editor and Settings.
+description: Where the keys of the Omarchy look are listed now.
+pagefind: false
 ---
 
-This page lists the keys of the Omarchy look, grouped by where they
-work. The status line along the bottom shows the ones that work where you
-are: the keys of the part that has the keyboard (the sidebar, its filter,
-the rows, the row panel, a SQL editor's script or its results), with
-`ctrl+h/l panes` wherever Ctrl+H and Ctrl+L move to another part. The app's own list (`?`) is shorter: it leaves out the keys of the
-dialogs and of the lists that open in an editor.
-
-A letter does its job when no text field has the keyboard. While a field
-has it, letters are typed into the field, and Esc gives the keyboard
-back. With vim keybindings (the look's own), the SQL editor has vim's
-modes besides: there Esc goes from insert mode to normal mode, and a
-second Esc gives the keyboard back.
-
-## Everywhere
-
-| Keys | Do |
-| --- | --- |
-| Ctrl+Shift+C | Open the connection picker. While you type in a field it copies what is selected instead |
-| Ctrl+Shift+1 to 9, Ctrl+Tab, Ctrl+Shift+Tab | Switch connection |
-| Ctrl+Shift+W | Close the connection |
-| Ctrl+T | New SQL editor |
-| Ctrl+Shift+D | Switch database, where the server has another. In its menu Ctrl+Enter opens the database in a new window instead |
-| Alt+1 to 9 | Go to that tab |
-| Ctrl+Shift+[ and ] | Previous and next tab |
-| Ctrl+W | Close the tab. While you type in a field it deletes a word instead; in the SQL editor's normal mode it does neither |
-| Ctrl+B | Show or hide the sidebar |
-| Ctrl+H, Ctrl+L | Move between the parts of the window |
-| Ctrl+K, Ctrl+J | In a SQL editor: up to the script, down to its results |
-| F6, Shift+F6 | Next and previous part of the window |
-| Ctrl+, | Settings |
-| Ctrl+=, Ctrl+-, Ctrl+0 | Larger and smaller text, or back to 13: the whole window, under a dialog too |
-| `:agents` | Show the Agents tab |
-| `:agents log` | Show the Agents tab's log |
-| `:history` | Show the [History tab](/tabletist/sql-editor/#history) |
-| `:history clear` | Clear this connection's history, once you answer `y` |
-| `:keys default` | Open every key in force in your editor, as `settings.toml` spells them, commented: a file to copy lines from, written again each time and never read |
-| `:keys cheatsheet` | Save the keys in force as a Markdown cheat sheet, where you say |
-| `:set calendar`, `:set nocalendar` | Show or hide the [calendar](/tabletist/editing-data/#the-calendar) under a date's editor, saved as its switch in Settings is |
-| `:update` | Show Settings › Updates, and check for a newer version there. Where Tabletist can install it, the footer asks `install <version> and restart?`: `y` downloads it and, once it is ready, restarts as Restart now does: with work open, the block lists the work, and `U` restarts when it is done; `n`, `N` or Esc does not |
-| `?` | The list of keys. Type to filter it by name, group or keys (`ctrl+r`), or press keys with Ctrl or Alt held to list the commands they are keys of. Esc clears the filter, then closes |
-
-Ctrl+P opens quick open from any pane: a picker at the top of the
-window that finds a table or view by name, in this connection or (Tab)
-in every open one. With nothing typed it lists what you opened lately,
-numbered; once you type, it lists what matches. Its commands stay on `:`.
-`/` in the sidebar still filters the sidebar's list.
-
-| Keys | Do |
-| --- | --- |
-| `Ctrl+P` | Open it |
-| `Ctrl+N`, `Ctrl+P`, Down, Up | Move in the list |
-| `Enter` | Open the one picked, or show its tab where it has one |
-| `1` to `9` | With nothing typed: open that recent. Once you type, digits are typed |
-| `Tab` | Search every open connection, or this one again |
-| `Ctrl+E` | [Export](/tabletist/browsing-data/#exporting) the table or view picked: it opens, with the export's float over it |
-| `Esc` | Close |
-
-## The picker
-
-| Keys | Do |
-| --- | --- |
-| `j` `k`, arrows | Move |
-| Enter | Connect, or show the connection if it is open already |
-| Shift+Enter | Open one more window of it |
-| `n` | New connection |
-| `e` | Edit |
-| `yy` then `p` | Duplicate |
-| `dd` | Delete, once you say so: `y` deletes it, `n` or Esc keeps it |
-| `/` | Filter the list |
-| `m` | Move the connection to a group: `j` `k`, Enter to pick one, Esc. **new group…** asks for its name in the status line |
-| `R` | Rename the connection's group in the status line: Enter renames, Esc keeps. A connection with no group of its own says so |
-| `g` | Head the list by group or by environment |
-| `a` | What agents may do on the connection: `j` `k`, Enter to set it, `t` for its Agents tab, Esc |
-| Esc | Cancel connecting |
-
-<a class="shot" href="/tabletist/assets/images/omarchy-connections.webp"><img src="/tabletist/assets/images/omarchy-connections.webp" alt="The connection picker in the Omarchy look, with its keys along the bottom" width="2560" height="1600" loading="lazy"></a>
-
-## The connection form
-
-| Keys | Do |
-| --- | --- |
-| Tab | Next field |
-| `u` | Paste a URL |
-| Ctrl+T | Test |
-| Ctrl+S | Save |
-| Ctrl+Enter | Save and connect |
-| Backspace, Delete | In the empty password field: forget the saved password |
-| Up, Down | In add table…'s or add column…'s list: move. Enter adds the one chosen, or in add column…'s puts a table chosen in the field for its columns, and Esc closes the field. In a Files connection's list of files: move. On a row of its join with saved connections: move to the row above or below |
-| Enter, Space | Choose the choice the cursor is on: a type, an environment, folder or files. On a closed section's heading (a Files connection's reading csv, join with saved connections or agents): open it, and on an open one, close it. On a row of join with saved connections: attach that connection, or let it go. On group: open its list of groups, where Up and Down move and Enter picks; new group… turns it into a field for a new group's name |
-| Ctrl+O | A Files connection: pick its folder, or add files to its list, in the file chooser |
-| Ctrl+N, Ctrl+P | A Files connection's folder, or the add line under its list of files, while the names a typed path starts are listed under it: move (Down and Up too). Enter takes one: a folder lists its own names, a file is added to the list. Esc closes the list. In the add line with nothing listed, Enter adds the path as typed, if it names a file from `/` or `~` |
-| `a` | A Files connection's list: add files |
-| `x` | A Files connection's list: take the file under the cursor off the list. The file stays on disk |
-| `R` | A Files connection's reading csv: take the override the cursor is on off. Other overrides still apply |
-| `t`, `e`, `s` | A Files connection's partial Test: read the column of the value that could not be read as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the Test runs again |
-| Esc | Cancel. In new group…'s field: back to the list of groups |
-
-<a class="shot" href="/tabletist/assets/images/omarchy-connection-edit.webp"><img src="/tabletist/assets/images/omarchy-connection-edit.webp" alt="The connection form in the Omarchy look, for a production database behind an SSH tunnel" width="2200" height="2032" loading="lazy"></a>
-
-## The sidebar
-
-| Keys | Do |
-| --- | --- |
-| `j` `k`, arrows, Home, End | Move |
-| Enter | Open the table or view, or fold or open a group |
-| `za` | Fold or open the group under the cursor; on a table of a group, fold its group |
-| `zM` `zR` | Fold every group, open every group |
-| `/` | Filter the list |
-| Enter, Esc | In the filter: back to the list |
-| `t` | Switch between tree and flat. The connection keeps its choice; Settings › Appearance sets the default |
-| `R` | Reload the list |
-| `ga` | Show the Agents tab |
-| `E` | [Export](/tabletist/browsing-data/#exporting) the table under the cursor: it opens, with the export's float over it |
-| Right-click | A table's or view's menu: open, structure, ddl, copy name, export… |
-| Ctrl+B | Hide the sidebar |
-
-A group's tables are drawn two cells in, with a `│` before them and
-without the group's prefix. The status line names the table under the
-cursor in full: `book_covers · table · 13 rows`.
-
-## The start screen
-
-A window with no tab open shows the start screen in the main pane: the
-connection in one line (a production connection gets its red strip there,
-with `read-only` where it is), the five tables, views and SQL editors you
-opened last on this connection, numbered, and under `start` the ways to
-begin. On your first visit it lists the largest tables instead, from the
-database's statistics, so nothing is queried (a SQLite file lists its
-tables by name). A `/` line under the connection holds the search. The
-status line says `-- START --` while no tab is open. After a connect the
-keyboard is in the sidebar; Ctrl+L gives it to the screen, whose border
-lights, and Ctrl+H puts it back.
-
-| Keys | Do |
-| --- | --- |
-| `1` to `9` | Open that row |
-| `/` | Search the tables and views; type to filter |
-| `t` | New SQL editor |
-| `d` | Switch database, where the server has another |
-| `e` | Edit the connection |
-| `a` | Show the Agents tab |
-
-With the search open, the matches replace the start lists:
-
-| Keys | Do |
-| --- | --- |
-| `Ctrl+N`, `Ctrl+P` | Move down and up the matches |
-| `Enter` | Open the one picked |
-| `Esc` | Clear the search and go back |
-
-## A table
-
-| Keys | Do |
-| --- | --- |
-| `j` `k` | Move by row |
-| `h` `l` | Move by column |
-| Arrows, Page Up, Page Down, Home, End | Move in the grid |
-| Ctrl+Alt+Left and Right | Previous and next page |
-| `/` | Filter with a WHERE line |
-| Ctrl+F | Filter bar |
-| `gd` | Follow the selected foreign key. On a row whose delete a foreign key refused, open the rows that hold it |
-| `ga` | Show the Agents tab |
-| `v` then `y` | Copy the cell |
-| `R` | Reload |
-| Ctrl+C | Cancel the running query |
-| `r`, `s`, `S` | Show the rows, the structure or the DDL, from any of them |
-| `t`, `e`, `x` | A Files table whose file could not be read, while its banner shows: read the column of the value as text, read that value as empty, or skip the file. Each is saved as an override under reading csv, and the connection opens again with it; skipping closes the table. `s` still shows the structure |
-| `:ddl` | The DDL view of the table under the sidebar's cursor (with the keyboard in the sidebar), or else of the table in front |
-| `E`, `:export` | [Export](/tabletist/browsing-data/#exporting) the table: the float. With a selection it starts on the selected rows, and a block on its columns. Tab moves, Space or Enter chooses, Enter on the save to line exports, Ctrl+R shows the SQL it runs, Esc closes. On the save to line, the names of its folder that start with what you typed are listed: Ctrl+N and Ctrl+P move, Enter takes one, Esc closes the list. Ctrl+O picks the file in the desktop's save dialog. In its column list Space includes, `K` and `J` move, `a` takes all and `n` none. After a failure `:export` does what its line offers: tries again, shows the SQL after a timeout, the float for another name, or the float on a file when the clipboard could not take the rows. A right-click on the rows offers export selection… too |
-| `:export json` | The float, in that format: `csv`, `tsv`, `json`, `jsonl`, `sql` or `md` |
-| `:w ~/Downloads/reviews.csv` | Export the table now, in the format of the ending, with its filter and sort. A name without a folder goes to your downloads folder. `:w!` replaces a file that is there |
-| `:export cancel` | Stop the running export: nothing is saved. With two or more running, a list of them: a digit, or Ctrl+N and Ctrl+P then Enter, cancels the one picked, Esc closes it |
-| `go` | While the status line says an export is done: open its folder (of the one it names, with several) |
-| Esc | While the status line says an export failed: put it away (the one it names) |
-
-`V` then `y` copies whole rows, with tabs between the values.
-
-## The Agents tab
-
-| Keys | Do |
-| --- | --- |
-| `y` | Copy the command that connects an agent |
-| `o` | Turn the agent server on, while it is off |
-| `s` | Settings › Agents, while the server is off or no agent is here |
-| `e` | Allow agents on this connection, while their access is off |
-| `j` / `k` | Move among the agents' sessions: those here, then those elsewhere |
-| `S` | Stop the selected session, wherever it works |
-| `X` | Stop every agent here, and turn this connection's access off |
-| Enter | Show the window of the connection the selected agent works on |
-| `l` | Show the log of agents' calls, and back |
-| `L` | In the log, every connection's calls, or this one's |
-| `/` | In the log, open its filters: the search, the agent and the result. Tab moves among them, Enter or Space picks |
-| Enter | In the log, show the selected call's details, and close them |
-| `o` | In the log, open the selected call's statement in a SQL editor, read-only and not run |
-| `E` | In the log, export the calls that pass its filters, as CSV or JSON Lines |
-| Esc | Close the log's filters, and keep them, or the call's details |
-| `j` / `k` | In the log, move among the calls |
-
-## The Structure view
-
-Ctrl+L brings the keyboard to its columns, as it does to the rows.
-
-| Keys | Do |
-| --- | --- |
-| `j` `k`, Up, Down | Move by column |
-| `gl` | Use the column under the cursor as the label for foreign keys |
-| `:label` | Choose that label from a list. In it, `j` `k` move, Enter chooses and Esc closes |
-| `:label auto` | Back to the app's own pick |
-| `:label none` | No label: rows are listed by their keys alone |
-| `:label` and a column's name | Use that column |
-
-The label is the column that the table's rows are read by in the list of a
-foreign key that points at it:
-[Editing data](/tabletist/editing-data/#the-label-column) says
-what it does. A key or a column of bytes is not taken, and the status line
-says why.
-
-## The DDL view
-
-`S` (or `ddl` in a table's header) shows its definition as text, as
-[Browsing data](/tabletist/browsing-data/#ddl) says: read-only,
-with line numbers. The header says where it comes from and from which
-server, and the outline beside the text lists its parts with how much each
-holds, the part the cursor is in marked. Click a part to go to it.
-
-| Keys | Do |
-| --- | --- |
-| `j` `k`, Up, Down | Move by line |
-| `gg` `G` | The first line and the last |
-| `]]` `[[` | The next part and the one before |
-| `V` | Select whole lines from the cursor's, or end the selection |
-| `y` | Copy the selected lines, or all of the text with none selected |
-| `e` | Open the text in a new SQL editor, which runs nothing |
-| Esc | End the selection (with none, Esc does what it does elsewhere: it closes Review SQL) |
-| `R` | Read it again; after an error, try again |
-
-The status line says how many lines are selected and which line the
-cursor is on.
-
-## The row panel
-
-| Keys | Do |
-| --- | --- |
-| Enter | Open the row panel, with the keyboard on its fields. Ctrl+L goes to it too |
-| Ctrl+Shift+R | Show or hide the row panel |
-| `j` `k`, Up, Down | Move between its fields |
-| Enter, `i` | Edit the field |
-| `[` `]` | Previous and next row, while the panel shows. Where there is an error to go to, the bracket waits for the key after it: `e` goes to the error, and any other key steps the row. A key that moves then moves on from there; a key that edits, and `:`, are dropped, so the edit never lands on the row you left: press it again |
-| `za` | Fold the documents in it |
-| `l` | On a JSON field, go into its tree: there `j` `k` move by line, `gg` `G` go to the first and last, `h` `l` fold or go up and in, `za` folds the line's node, `yy` copies the line's value and `yp` its path, and Esc goes back to the field |
-| `cc`, `x`, `D`, `u` | Work on the field as they do on its cell |
-| `E` | [Export](/tabletist/browsing-data/#exporting) the panel's row alone: the float |
-| Ctrl+H | Back to the grid, on that field's cell |
-| Esc | From its fields, back to the rows. From the rows, close it |
-
-## Editing
-
-| Keys | Do |
-| --- | --- |
-| `i` | Edit the cell |
-| `cc` | Edit the cell from nothing |
-| `o`, `O` | Add a row below the cursor's row, or above it |
-| `yy` | Yank the cursor's row, and put it on the clipboard |
-| `p`, `P` | Put a copy of the yanked row below the cursor's row, or above it |
-| `dd` | Delete the row: mark it for deletion, or restore a marked row. A new row that is not saved yet is dropped |
-| `3dd` | The same for the cursor's row and the two after it. Any count works, up to 1,000 rows. The cursor moves to the row after them |
-| `v`, Ctrl+V | Start a selection of cells, or a block, on the cursor's cell. The moves stretch it. The status line reads `-- VISUAL --` or `-- VISUAL BLOCK --` and its size |
-| `V` | Start a selection of rows on the cursor's row. `j`, `k` and the other moves extend it. The status line reads `-- VISUAL LINE --` and counts its rows |
-| `y` | In a selection: copy it, with tabs between the values, and leave it |
-| `gy` | [Copy as](/tabletist/browsing-data/#copying): the selection, or the cursor's row, in a format. One letter picks: `c` csv, `t` tsv, `j` json, `m` markdown, `s` sql insert, `n` column names. Ctrl+N and Ctrl+P move, Enter picks, Esc closes. In the row panel it copies the row, but not a new one. A selection past the clipboard's limit copies nothing: the line ends `E export`, the selection stays, and `E` opens the float on it in that format, to a file |
-| `d` | In a selection of rows: delete its rows, or restore them where all are marked. New rows among them are dropped |
-| Esc, or the key that started it | Leave the selection |
-| Enter, Tab, Shift+Tab | Keep the edit and move down, right or left |
-| Esc | Leave the editor and keep the edit |
-| Ctrl+C | Drop the edit |
-| Ctrl+N, Ctrl+P, Down, Up, Page Down, Page Up | Move in a foreign key cell's list |
-| Enter, Tab | In that list: set the cell to the highlighted row |
-| Esc | In that list: close it and leave the cell as it was |
-| Ctrl+L | In that list: choose the column that labels it. In the chooser, `j` `k`, Ctrl+N, Ctrl+P and the arrows move, Enter chooses and Esc closes |
-| Alt+Enter | Open the large editor. In it, Ctrl+Enter applies, Esc keeps the text, Ctrl+C drops it and Ctrl+Shift+F formats JSON |
-| `x` | Set NULL. On a column that cannot be NULL, the status line says so |
-| `D` | Set DEFAULT, where the column has a default |
-| Space | Flip a boolean cell: true, false, NULL |
-| `u` | Revert the cell |
-| `:w`, Ctrl+S | Save all pending changes |
-| `:e!` | Discard all pending changes |
-| `:diff` | Show the SQL of the pending changes |
-| `Y` | Copy that SQL, while it shows |
-| `]e`, `[e` | Next and previous error: a cell to fix, or a row a save failed on. Past the last it starts again at the first |
-| Esc | Close that SQL |
-
-A date or time cell has no key for the time of the save: type `now()`
-into it.
-
-The `:` prompt takes `w`, `e!` and `diff` on a table, the `label` lines in
-its Structure view, `ddl` from any pane, `ro` and `rw` in a SQL editor, and
-nothing else.
-
-<a class="shot" href="/tabletist/assets/images/omarchy-edit-review.webp"><img src="/tabletist/assets/images/omarchy-edit-review.webp" alt="The :diff panel above the status line, showing the statement a save will run" width="2560" height="1600" loading="lazy"></a>
-
-A save can ask you something first. Each question has its own keys:
-
-| Question | Keys |
-| --- | --- |
-| A save to production | Type the database's name, then Enter. Where the connection names no database, its own name. Esc goes back |
-| A row that changed on the server | `o` overwrite, `s` use the server's values, `k` or Esc keep mine and reload. PgUp and PgDn scroll |
-| A row that was deleted on the server | `d` discard my changes, `k` or Esc keep them pending |
-| Leaving with pending changes | `w` write, `d` discard, Esc stay |
-
-<a class="shot" href="/tabletist/assets/images/omarchy-edit-conflict.webp"><img src="/tabletist/assets/images/omarchy-edit-conflict.webp" alt="The conflict box in the Omarchy look, with a letter for each answer" width="2560" height="1600" loading="lazy"></a>
-
-## The SQL editor
-
-| Keys | Do |
-| --- | --- |
-| Ctrl+Enter | Run the statement at the cursor, the whole script or the selection, as Settings › Editor says |
-| Ctrl+Shift+Enter | Run all |
-| Ctrl+C | Cancel the run, while one runs. With none running it copies |
-| Esc, Ctrl+[ | In insert mode, normal mode. In normal mode, leave the editor: the letters below are read from then on |
-| Ctrl+R | In normal mode: redo |
-| vim's keys | In normal and visual mode: moves, `d` `c` `y`, `p`, `u` and Ctrl+R, `v` and `V`, as the [SQL editor guide](/tabletist/sql-editor/#vim) lists them |
-| Ctrl+J | Give the keyboard to the results. Ctrl+K gives it back to the script |
-| `]e`, `[e` | Put the cursor where the last run's error is, while the script is the one that ran |
-| `=` | Format, with the keyboard out of the text. In normal mode, `==` formats the statement at the cursor and `gg=G` all of it |
-| Tab, Shift+Tab | Indent, outdent, in the text: at the cursor, or every line of the selection |
-| `:ro`, `:rw` | Read-only and read-write runs, from normal mode or with the keyboard out of the text |
-| `:w` | Nothing: vim's write, where the editor has nothing to write, and never writes to the database |
-| `:export`, `:export json` | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result): the float, in a format if you name one |
-| `:w ~/Downloads/query-1.csv` | Export the result's loaded rows now, in the format of the ending. `:w!` replaces a file that is there |
-| Ctrl+Space | Complete |
-| `y`; `n`, Enter or Esc | When the status line asks before a run that changes every row of a table (an `UPDATE` or a `DELETE` without `WHERE`, a `TRUNCATE`): run it; do not |
-
-<a class="shot" href="/tabletist/assets/images/omarchy-sql.webp"><img src="/tabletist/assets/images/omarchy-sql.webp" alt="A SQL editor in the Omarchy look, with its result under it and the run keys in the status line" width="2560" height="1600" loading="lazy"></a>
-
-While the completion list is open:
-
-| Keys | Do |
-| --- | --- |
-| Up, Down, Ctrl+P, Ctrl+N | Move in the list |
-| Tab | Accept |
-| Enter | Accept, except when it stays a line break: [the SQL editor guide says when](/tabletist/sql-editor/#completion) |
-| Esc | Close the list |
-
-On a result, with the keyboard out of the editor:
-
-| Keys | Do |
-| --- | --- |
-| `j` `k`, `h` `l` | Move in the result |
-| `v`, Ctrl+V, `V` | Select cells, a block, or whole rows, as in a table. `y` copies the selection and Esc leaves it |
-| `gy` | [Copy as](/tabletist/browsing-data/#copying): the selection in a format |
-| `E` | [Export the result](/tabletist/browsing-data/#exporting-a-sql-result): the float. With a selection it starts on the selected rows. In it, run again without the limit is offered where `a` (show all) is |
-| Enter | Show the selected row in the row panel |
-| Ctrl+Shift+R | Show or hide the row panel |
-| `[` `]` | Previous and next row, while the panel shows |
-
-When a read-only run refused a write, the card in Messages has its own
-letters: `e` edits the connection, and `w` allows writes in this tab or
-runs the statements again in a read-write transaction, whichever the card
-offers.
-
-Under a result the limit cut, `a` shows all of it. When the timeout
-stopped a run, `t` runs it again without one. Times read "45s", "1m" and
-"1m 30s" in this look.
-
-## The History tab
-
-| Keys | Do |
-| --- | --- |
-| `j` `k`, arrows | Move among the statements |
-| `r` | Run the selected read again, in a new SQL tab. On a write the status line says that writes open with Enter |
-| Enter | Open the selected statement in a SQL tab, a write's in a read-only one |
-| `a` | On an agent's statement: open its call in the Agents tab's log |
-| `f` | On a filter's: open its table with that filter and sort |
-| `y` | Copy the selected statement |
-| `/` | The filter line: plain words search the SQL; `source:sql`, `source:save`, `source:filter`, `source:agent`, `source:export`, `result:ok`, `result:error`, `result:cancelled` and `result:saved` choose. A token it does not know shows in red and is left out. Esc closes the line and keeps it |
-| `y`, `n` or Esc | Clear the history, or keep it, when `:history clear` asks |
-
-## Settings
-
-| Keys | Do |
-| --- | --- |
-| `j` `k` | Move |
-| `h` `l` | Change the option. On the language row: System, English, Português (Brasil), then Русский; System is there only where Tabletist has a translation of the system's language, and `R` puts it back either way |
-| Space | Toggle the option |
-| Ctrl+H, Ctrl+L | The pane before or after: General, Appearance, Editor, Keyboard, Agents, Updates |
-| Enter | On the Agents pane: show the Agents tab, Connections or the log, from the status, access or log row. On the Editor pane's keep row: show the History tab |
-| `y` | On the Agents pane: copy the command that connects Claude Code. On the Updates pane, where your package manager, Homebrew or cargo updates Tabletist: copy its command |
-| `c` | On the Updates pane: check for a newer version now |
-| `n` | On the Updates pane, while a version is offered: its release notes in `$PAGER` (`less` without one), in a terminal; where none can be started, its page in the browser |
-| `S` | On the Updates pane: skip the version offered |
-| `U` | On the Updates pane: download and install the version offered; once it is ready, restart into it; with work open, restart when it is done, or, pressed again, don't; after a download or an install that failed, download it again |
-| Ctrl+C | On the Updates pane: cancel the download |
-| Ctrl+E | Open `settings.toml` in your editor |
-| `R` | Reset the option. The agent server's switch is left as it is |
-| `D`, `n` | On the Editor pane, once keep is set to don't keep: delete the history kept, or keep it |
-| Esc | Close |
-
-## Settings › Keyboard
-
-The Keyboard pane lists the commands by group, each with the scope its
-keys work in and the keys, and changes them: the defaults are the ones on
-this page. A command marked `not built yet` has its keys kept for it, and
-they do nothing until it is built; `:keys default` marks its lines so.
-
-| Keys | Do |
-| --- | --- |
-| `j` `k` | Move |
-| `h` `l` | The group before or after |
-| Enter | Record new keys for the command |
-| `dd` | Unbind it: none of its keys does anything |
-| `R` | Put its keys back |
-| `/` | Filter the commands by name, group or keys typed (`ctrl+r`). Enter or Esc gives the keys back to the list |
-| `?` | Then press keys: list the commands they are keys of. Esc lists them all again |
-| Ctrl+E | Open `settings.toml` in your editor |
-| Esc | Close |
-
-While a command records, `press keys…` stands in its keys. A chord is
-taken at once. Letters gather into keys of several (`gd`), which end 800
-ms after the last letter or on Enter, and a line of the prompt (`:w`)
-ends on Enter; Backspace takes a letter back and Esc gives up. A command
-takes keys of the kind it has: Delete row typed letters, Toggle sidebar a
-chord, Save changes a line or a chord, and new keys of one kind leave its
-keys of the other. Super is never bound (Hyprland owns it), nor are `:`
-alone and Esc, nor vim's insert keys (`ctrl+w`, `ctrl+h`, `ctrl+u`,
-`ctrl+r`) in an editor, nor letters that start with a digit, which is a
-count. Keys another command has offer `[s] swap` where the exchange can
-stand: that command gives up the keys and gets the ones this one had. The file beside the list shows the keys' part of
-`settings.toml` as it is.
-
-The Mac's keys are in [Tabletist on macOS](/tabletist/macos/#the-keyboard),
-and the keys of the macOS and Windows looks together in
-[Keyboard shortcuts](/tabletist/keyboard-shortcuts/).
+The keys of the Omarchy look are in
+[Keyboard shortcuts](/tabletist/keyboard-shortcuts/#the-omarchy-look) now,
+grouped as they were here, with Linux (Omarchy) chosen in the header.
diff --git a/docs/src/content/docs/omarchy.md b/docs/src/content/docs/omarchy.md
index cd86d81a..fe90ad26 100644
--- a/docs/src/content/docs/omarchy.md
+++ b/docs/src/content/docs/omarchy.md
@@ -1,94 +1,13 @@
 ---
 title: The Omarchy look
-description: How Tabletist looks and works on Linux, how it follows the Omarchy theme, how to use your own colors, and its font.
+description: Where the Omarchy look's themes, Settings screen, font and keys are described now.
+pagefind: false
 ---
 
-On Linux, Tabletist takes the Omarchy look: square corners, the keyboard
-first, vim keys, and the desktop's monospace font throughout. Every Linux
-desktop gets it until you choose otherwise. On macOS and Windows the app
-starts in its classic look. **Settings › Appearance › Interface** switches
-between the two at once, on every system: on Linux the classic look is the
-macOS one with its keys written with Ctrl, as Windows writes them. In this
-look the setting is the `interface` row, first in `appearance`.
+What used to be this page is in two others now:
 
-<a class="shot" href="/tabletist/assets/images/omarchy-table.webp"><img src="/tabletist/assets/images/omarchy-table.webp" alt="Tabletist in its Omarchy look: a table filtered with a WHERE line, a row open beside it, and key hints along the bottom" width="2880" height="1800" loading="lazy"></a>
-
-Its keys, grouped by where they work, have a page of their own:
-[Omarchy keys](/tabletist/omarchy-keys/).
-
-## Themes
-
-On Omarchy, Tabletist follows the current theme and recolors when you
-switch themes, while it runs. On another Linux desktop it follows the
-system's light or dark setting.
-
-Tabletist maps an Omarchy theme onto its own palette with a template. The
-one it ships is
-[`contrib/omarchy/tabletist.json.tpl`](https://github.com/igor-alexandrov/tabletist/blob/main/contrib/omarchy/tabletist.json.tpl)
-in the source; a `tabletist.json.tpl` of your own in
-`~/.config/omarchy/themed` is used instead.
-
-### Pinning a theme
-
-**Settings › Appearance** shows the theme drawn now and the palette it
-gave. `l` on the theme row pins the theme Omarchy shows: Tabletist keeps
-it when you switch Omarchy's theme, and `h` follows Omarchy again.
-
-A theme can also be pinned in `settings.toml`, by the name of an Omarchy
-theme, yours or one Omarchy ships:
-
-```toml
-[appearance]
-theme = "Tokyo Night"
-```
-
-### Your own colors
-
-A palette file in the `themes` folder of Tabletist's settings folder can
-replace the desktop's colors. Pin it by its file's name:
-
-```toml
-[appearance]
-theme = "my-theme.json"
-```
-
-A name alone (`"my-theme"`) is an Omarchy theme's first, and the
-palette's only where no Omarchy theme has it. A file or an Omarchy
-theme's folder anywhere is pinned by its path, starting with `/` or `~/`:
-
-```toml
-[appearance]
-theme = "~/themes/my-theme.json"
-```
-
-A pin that cannot be found or read is told in the status line once a
-connection is open, and on the theme row of Settings › Appearance, and
-Tabletist follows the desktop instead. The folder and the file are described in
-[Files and command line](/tabletist/files-and-command-line/).
-
-## The Settings screen
-
-Cmd/Ctrl+, opens Settings. In the Omarchy look it is a full screen with
-`settings.toml` shown beside the options. Edits made to the file in your
-editor are applied while Tabletist runs.
-
-### The font and its size
-
-Tabletist draws in the desktop's monospace font, as fontconfig resolves
-it (`omarchy font set` changes it), and **Settings › Appearance** names the
-font drawn. Another font is named in `settings.toml` by its fontconfig
-name; one fontconfig does not have is drawn as the system's monospace,
-and the font row says so:
-
-```toml
-[appearance]
-font = "Fira Code"
-font_size = 15
-```
-
-The size, 9 to 32, sizes the whole window, as a terminal's font size
-does: rows and panes grow with it. `h` and `l` on the size row change it,
-and so do Ctrl+= and Ctrl+- anywhere in the window, which the status line
-says for 4 seconds; Ctrl+0, or `R` on the row, puts back 13.
-
-<a class="shot" href="/tabletist/assets/images/omarchy-settings.webp"><img src="/tabletist/assets/images/omarchy-settings.webp" alt="The Settings screen in the Omarchy look: the options on the left and settings.toml on the right" width="2880" height="1800" loading="lazy"></a>
+- [Your look](/tabletist/your-look/#the-omarchy-look), with Linux
+  (Omarchy) chosen in the header: its themes, your own colors, the
+  Settings screen and the font.
+- [Keyboard shortcuts](/tabletist/keyboard-shortcuts/#the-omarchy-look),
+  with Linux (Omarchy) chosen: its keys, grouped by where they work.
diff --git a/docs/src/content/docs/what-is-tabletist.md b/docs/src/content/docs/what-is-tabletist.md
index 35912419..3a1da6e8 100644
--- a/docs/src/content/docs/what-is-tabletist.md
+++ b/docs/src/content/docs/what-is-tabletist.md
@@ -80,8 +80,8 @@ Hyprland first), macOS and Windows.
 - **Looks at home.** A macOS look in IBM Plex, and on Linux the Omarchy
   look: square, keyboard first, with vim keys. **Settings › Keyboard**
   changes the keys.
-  Read about [the Omarchy look](/tabletist/omarchy/) and
-  [Tabletist on macOS](/tabletist/macos/).
+  [Your look](/tabletist/your-look/) says how each look works on its
+  system.
 - **Speaks your language.** The app is in English, Português (Brasil) and
   Русский: **Settings › General › Language**, or your system's language.
   [Help translate it](/tabletist/translating/).
diff --git a/docs/src/moved.json b/docs/src/moved.json
index d1a0aae5..62b3d702 100644
--- a/docs/src/moved.json
+++ b/docs/src/moved.json
@@ -126,26 +126,65 @@
 		"command-line-options": "files-and-command-line/#command-line-options"
 	},
 	"omarchy": {
-		"the-keyboard": "omarchy-keys/",
-		"everywhere": "omarchy-keys/#everywhere",
-		"the-picker": "omarchy-keys/#the-picker",
-		"the-connection-form": "omarchy-keys/#the-connection-form",
-		"the-sidebar": "omarchy-keys/#the-sidebar",
-		"the-start-screen": "omarchy-keys/#the-start-screen",
-		"a-table": "omarchy-keys/#a-table",
-		"the-agents-tab": "omarchy-keys/#the-agents-tab",
-		"the-structure-view": "omarchy-keys/#the-structure-view",
-		"the-ddl-view": "omarchy-keys/#the-ddl-view",
-		"the-row-panel": "omarchy-keys/#the-row-panel",
-		"editing": "omarchy-keys/#editing",
-		"the-sql-editor": "omarchy-keys/#the-sql-editor",
-		"the-history-tab": "omarchy-keys/#the-history-tab",
-		"settings": "omarchy-keys/#settings",
-		"settings--keyboard": "omarchy-keys/#settings--keyboard",
-		"settings-1": "omarchy/#the-settings-screen"
+		"themes": "your-look/#themes",
+		"pinning-a-theme": "your-look/#pinning-a-theme",
+		"your-own-colors": "your-look/#your-own-colors",
+		"the-settings-screen": "your-look/#the-settings-screen",
+		"the-font-and-its-size": "your-look/#the-font-and-its-size",
+		"the-keyboard": "keyboard-shortcuts/#the-omarchy-look",
+		"everywhere": "keyboard-shortcuts/#everywhere",
+		"the-picker": "keyboard-shortcuts/#the-picker",
+		"the-connection-form": "keyboard-shortcuts/#the-connection-form",
+		"the-sidebar": "keyboard-shortcuts/#the-sidebar",
+		"the-start-screen": "keyboard-shortcuts/#the-start-screen",
+		"a-table": "keyboard-shortcuts/#a-table",
+		"the-agents-tab": "keyboard-shortcuts/#the-agents-tab",
+		"the-structure-view": "keyboard-shortcuts/#the-structure-view",
+		"the-ddl-view": "keyboard-shortcuts/#the-ddl-view",
+		"the-row-panel": "keyboard-shortcuts/#the-row-panel",
+		"editing": "keyboard-shortcuts/#editing-in-the-omarchy-look",
+		"the-sql-editor": "keyboard-shortcuts/#the-sql-editor",
+		"the-history-tab": "keyboard-shortcuts/#the-history-tab",
+		"settings": "keyboard-shortcuts/#settings",
+		"settings--keyboard": "keyboard-shortcuts/#settings--keyboard",
+		"settings-1": "your-look/#the-settings-screen"
 	},
 	"editing-data": {
 		"edit-files": "editing-files/",
 		"edit-a-duckdb-file": "editing-files/#edit-a-duckdb-file"
+	},
+	"omarchy-keys": {
+		"everywhere": "keyboard-shortcuts/#everywhere",
+		"the-picker": "keyboard-shortcuts/#the-picker",
+		"the-connection-form": "keyboard-shortcuts/#the-connection-form",
+		"the-sidebar": "keyboard-shortcuts/#the-sidebar",
+		"the-start-screen": "keyboard-shortcuts/#the-start-screen",
+		"a-table": "keyboard-shortcuts/#a-table",
+		"the-agents-tab": "keyboard-shortcuts/#the-agents-tab",
+		"the-structure-view": "keyboard-shortcuts/#the-structure-view",
+		"the-ddl-view": "keyboard-shortcuts/#the-ddl-view",
+		"the-row-panel": "keyboard-shortcuts/#the-row-panel",
+		"editing": "keyboard-shortcuts/#editing-in-the-omarchy-look",
+		"the-sql-editor": "keyboard-shortcuts/#the-sql-editor",
+		"the-history-tab": "keyboard-shortcuts/#the-history-tab",
+		"settings": "keyboard-shortcuts/#settings",
+		"settings--keyboard": "keyboard-shortcuts/#settings--keyboard"
+	},
+	"macos": {
+		"install": "your-look/#install-on-macos",
+		"the-window": "your-look/#the-window-on-macos",
+		"the-keyboard": "keyboard-shortcuts/",
+		"everywhere": "keyboard-shortcuts/#the-window",
+		"quick-open": "keyboard-shortcuts/#the-window",
+		"the-picker": "keyboard-shortcuts/#connections",
+		"the-connection-dialog": "keyboard-shortcuts/#connections",
+		"the-sidebar": "keyboard-shortcuts/#tables",
+		"a-table": "keyboard-shortcuts/#tables",
+		"editing": "keyboard-shortcuts/#editing",
+		"the-sql-editor": "keyboard-shortcuts/#sql-editor",
+		"the-history-tab": "keyboard-shortcuts/#sql-editor",
+		"the-keychain": "your-look/#the-keychain",
+		"ssh-agents": "your-look/#ssh-agents-on-macos",
+		"files": "your-look/#files-on-macos"
 	}
 }
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 25 pages`; every `moved.json` entry lands.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/omarchy.md docs/src/content/docs/omarchy-keys.md docs/src/content/docs/macos.md docs/src/moved.json docs/src/content/docs/editing-data.md docs/src/content/docs/browsing-data.md docs/src/content/docs/agents.md docs/src/content/docs/what-is-tabletist.md docs/src/content/docs/index.mdx AGENTS.md
git commit -m "Send the Looks group's pages and anchors on to their new places"
```

### Task 4: Check by eye, then the pull request

Not a test: in headless Chromium (`playwright-core`, `executablePath: '/usr/bin/chromium'`, outside the repository), with `npx astro preview --port 4329`:

1. Your look and Keyboard shortcuts in each of the four looks: only that look's part and headings, in the page and in "On this page"; without JavaScript, every part.
2. Old anchors land: `omarchy-keys/#editing` on `keyboard-shortcuts/#editing-in-the-omarchy-look`, `omarchy/#themes` on `your-look/#themes`, `omarchy/#settings-1` on `your-look/#the-settings-screen`, `macos/#the-keychain` on `your-look/#the-keychain`, `macos/#a-table` on `keyboard-shortcuts/#tables`.
3. No console error.

Stop the preview after. Commit this plan and the spec, push, and open the pull request against `main`.
