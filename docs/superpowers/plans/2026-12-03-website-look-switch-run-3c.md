# The website's look switch, run 3c: Connections and the rest, implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mark the pages outside the Looks group that runs 1 to 3b left, for the four looks, so each look reads its own keys and sentences there, and the reading with every look written out stays today's text but for where a key is written.

**Architecture:** The markers do all of it: no code changes. Keys are `:key`, sentences for one look `:look[...]{omarchy all}`, and mixed text a version per look beside the `{all}` one, as in runs 3a and 3b.

**Tech Stack:** Astro 7.3.6, Starlight 0.43.2, `node --test`.

**Spec:** `docs/superpowers/specs/2026-12-02-website-look-switch-design.md`, How it ships and Decisions ("While building run 3c"). Run 3b's plan: `docs/superpowers/plans/2026-12-03-website-look-switch-run-3b.md`.

This is run 3c of 5, from `main` after #428. Run 4 makes one page of the Looks group.

## Files

- Modify `docs/src/content/docs/connections.md`, `getting-started.md`, `speed-and-security.md`, `download.md`, `browsing-data.md`, and the spec.

These stay as they are:

- Files and command line, Administrator policy, Build from source: they speak of the systems (folders, packages), not of a look.
- Translating: its keys are examples of what not to translate.
- Editing files: it speaks of Windows the system alone (run 3a).
- The connections file: nothing per look.
- What is Tabletist and the home page: their looks paragraph points to the Looks group, which run 4 replaces; run 4 rewrites them.

Run `npm`, `node` and `npx` from `docs/` and `git` from the repository root. Every commit builds.

## What the app does, checked against the code

- The Omarchy picker's line for a Files connection writes what it joins by its SQL name, with "+1", "+2" for the others, as the classic looks do (`src/ui/picker.rs`, `Joins::terminal`).
- A database opens in a new window with Ctrl-click or Ctrl+Enter in both Linux looks and on Windows, Cmd-click or Cmd+Enter on macOS (the Omarchy keys' table: Ctrl+Enter in Switch database's menu).
- No look's sidebar lists the objects opened recently (`src/ui/mod.rs`, `opening_an_object_puts_it_first_in_the_recents`: "the sidebar lists none"); the start screen and quick open do. Getting started and Browsing data said otherwise, and lose that sentence.
- Linux's classic look reads Windows' keys (`Layout::Windows`), so a `:key` needs no `linux` value; what macOS, Windows or Linux does as a system (the keyring, the Dock, the OpenSSH agent, privacy settings) stays for every look.

## The rules, in the order they come up

- A key in a sentence is `:key`, with the Omarchy look's key where the label has Mod: `:key[Mod+O]{omarchy="Ctrl+Shift+C"}` reads "Cmd/Ctrl+O (Ctrl+Shift+C in the Omarchy look)" with every look written out. "Escape" is `:key[Esc]`, the name the caps know.
- A sentence for the Omarchy look alone is `:look[In the Omarchy look ...]{omarchy all}`; a list item made of passages alone is a passage itself.
- Text that mixes looks gets a version per look beside the `{all}` one, and a version keeps the facts the page gave for every look. Classic text names `mac win linux`; a modifier click is `Cmd-click` for `mac` and `Ctrl-click` for `win linux` (and `omarchy` where it clicks too).
- A passage stays on one line.

---

### Task 1: Connections

**Files:**
- Modify: `docs/src/content/docs/connections.md`

- [ ] **Step 1: Mark the page**

````diff
diff --git a/docs/src/content/docs/connections.md b/docs/src/content/docs/connections.md
index 127b4f65..e9d47d0c 100644
--- a/docs/src/content/docs/connections.md
+++ b/docs/src/content/docs/connections.md
@@ -11,7 +11,7 @@ first one, start with [Getting started](/tabletist/getting-started/#add-a-connec
 
 ## The picker
 
-Cmd/Ctrl+O (Ctrl+Shift+C in the Omarchy look) opens the picker with your
+:key[Mod+O]{omarchy="Ctrl+Shift+C"} opens the picker with your
 saved connections. Each row shows
 the connection's environment and when it was last used, and
 **Find connection…** searches by name, by the group you gave it, or by
@@ -30,32 +30,30 @@ written in another case is the same group.
 To move a connection to another group, pick one under **Group** in its
 row's menu (its **…** button, or a right-click): the groups the picker
 shows, its own ticked, and **New group…**, which opens its form with the
-Group field ready for a name. In the Omarchy look, `m` lists the groups
-(`j` `k`, Enter, Esc), and **new group…** there asks for the name in the
-status line. Picking the group it would be in anyway takes its own away.
+Group field ready for a name. :look[In the Omarchy look, `m` lists the groups (`j` `k`, :key[Enter], :key[Esc]), and **new group…** there asks for the name in the status line.]{omarchy all}
+Picking the group it would be in anyway takes its own away.
 
 A group you named is renamed from its heading: right-click it and choose
-**Rename group…**, or, in the Omarchy look, press `R` on one of its rows
-and type the new name in the status line. Enter renames every connection
-under the heading, and Esc keeps the name. Renaming a group to the name of
+**Rename group…**:look[, or, in the Omarchy look, press `R` on one of its rows and type the new name in the status line]{omarchy all}.
+:key[Enter] renames every connection under the heading, and :key[Esc]
+keeps the name. Renaming a group to the name of
 another puts the two together. Local, Remote and a shared name are not
 groups you named, and have nothing to rename.
 
 The switch after **Find connection…**, **Groups** or **Environment**,
 heads the list by environment instead: Production, Staging, Dev, Local,
 then No environment, each connection in the order you saved it, and an
-environment with none left out. In the Omarchy look the switch is
-`groups` `env` at the right of the filter line, and `g` flips it. The
-picker remembers the choice. Folding a heading keeps to its view, so a
+environment with none left out. :look[In the Omarchy look the switch is `groups` `env` at the right of the filter line, and `g` flips it.]{omarchy all}
+The picker remembers the choice. Folding a heading keeps to its view, so a
 group named Production and the Production environment fold apart, and
-an environment's heading has nothing to rename: a row's menu, `m` and `R`
-still act on its group.
+an environment's heading has nothing to rename: :look[a row's menu, `m` and `R` still act]{omarchy all}:look[a row's menu still acts]{mac win linux}
+on its group.
 
-A connection can be open more than once. Enter shows a connection that is
-already open, and Shift+Enter, or **Open another** in its row's menu,
+A connection can be open more than once. :key[Enter] shows a connection
+that is already open, and :key[Shift+Enter], or **Open another** in its row's menu,
 opens one more window of it, on its saved database.
 
-Cmd/Ctrl+Backspace (`dd` in the Omarchy look), **Delete** in a row's menu,
+:key[Mod+Backspace]{omarchy="`dd`"}, **Delete** in a row's menu,
 or **Delete** in the connection's form asks at the bottom of the picker
 before it deletes the connection. Where the keyring holds a secret of
 the connection, it names the one that goes with it: the password, the
@@ -71,9 +69,9 @@ what was last open on it.
 The chip of the connection you are in (the start screen's **Switch
 database** and quick open's open the same menu) lists the server's other
 databases, where it has more than one. Picking one switches the window to
-it: the tables close, and the SQL editors stay. Cmd-click or Cmd+Enter
-(Ctrl on Windows and Linux, Ctrl+Enter in the Omarchy look) opens it in a
-new window instead, right after this one and in front, with a session of
+it: the tables close, and the SQL editors stay.
+:look[Cmd-click or Cmd+Enter (Ctrl on Windows and Linux, Ctrl+Enter in the Omarchy look)]{all}:look[Cmd-click or :key[Mod+Enter]]{mac}:look[Ctrl-click or :key[Mod+Enter]]{win linux}:look[Ctrl-click or :key[Ctrl+Enter]]{omarchy}
+opens it in a new window instead, right after this one and in front, with a session of
 its own. The row under the pointer or the keyboard names the key. The new
 window connects with the password this one connected with, so nothing is
 asked again, and this one keeps its tables, editors and edits. Do it on
@@ -87,7 +85,7 @@ window opens again on its own database, with its own tables where
 | Field | Notes |
 | --- | --- |
 | **Name** | Left empty, it becomes `user@host:port/database`, the file's name or the BigQuery project |
-| **Type** | SQLite, PostgreSQL, MySQL, BigQuery or Files, as radio buttons in rows above the name. In the Omarchy look each type is a Tab stop and Enter or Space picks it; in the other looks the type is one Tab stop and the arrow keys choose. MySQL is also for [MariaDB](#mariadb). Changing it keeps the name, the environment and whatever was typed for the other types until the dialog closes. Saving a connection you have used under another type asks first |
+| **Type** | SQLite, PostgreSQL, MySQL, BigQuery or Files, as radio buttons in rows above the name. :look[In the Omarchy look each type is a Tab stop and Enter or Space picks it; in the other looks the type is one Tab stop and the arrow keys choose.]{all}:look[The type is one Tab stop and the arrow keys choose.]{mac win linux}:look[Each type is a Tab stop and :key[Enter] or :key[Space] picks it.]{omarchy} MySQL is also for [MariaDB](#mariadb). Changing it keeps the name, the environment and whatever was typed for the other types until the dialog closes. Saving a connection you have used under another type asks first |
 | **Group** | The group the picker lists it under: one the picker shows, or **New group…**, which turns the box into a field for a new group's name (Esc goes back). A connection put in the group it would be in anyway, the name it shares, Local or Remote, has none of its own, and follows its name and server. See [The picker](#the-picker) |
 | **Environment** | local, dev, staging, production or none. Sets the connection's color |
 | **File** | SQLite only |
@@ -130,15 +128,7 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   are left out, and a file added later shows the next time the connection
   opens. **Files** is a list you add files to (**Add files…**); × takes a
   file off the list and never off the disk.
-- In the Omarchy look the folder is typed, or picked with Ctrl+O, and the
-  list has an **add** line under it for a file's path. While you type a
-  path that starts with `/` or `~`, the names of its folder that start
-  with its last part are listed under the line: folders for the folder,
-  and folders and the files a Files connection reads for the add line.
-  Ctrl+N and Ctrl+P (or Down and Up) move, Enter takes one (a folder
-  lists its own names next, a file is added), and Esc closes the list.
-  Tab moves on and never completes. Enter in the add line with nothing
-  listed adds the path as typed, if it names a file from `/` or `~`.
+- :look[In the Omarchy look the folder is typed, or picked with :key[Ctrl+O], and the list has an **add** line under it for a file's path. While you type a path that starts with `/` or `~`, the names of its folder that start with its last part are listed under the line: folders for the folder, and folders and the files a Files connection reads for the add line. :key[Ctrl+N] and :key[Ctrl+P] (or :key[Down] and :key[Up]) move, :key[Enter] takes one (a folder lists its own names next, a file is added), and :key[Esc] closes the list. :key[Tab] moves on and never completes. :key[Enter] in the add line with nothing listed adds the path as typed, if it names a file from `/` or `~`.]{omarchy all}
 - Under the source, Tabletist says what it found: `4 files · 2.5 GB · CSV,
   Parquet, NDJSON`, and the tables they become.
 - A table's name is the file's name without its extension, in lower case,
@@ -151,8 +141,8 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   read with a tab) and **Column types** (from the first 20,000 rows, from
   all rows, which is slower, or everything as text). Closed, it says the
   three on one line, and how many overrides there are. A change for one
-  file, such as a column read as text, shows under them with **Reset**
-  (`R` in the Omarchy look, on the override's row); for now an override
+  file, such as a column read as text, shows under them with
+  **Reset**:look[ (`R` in the Omarchy look, on the override's row)]{omarchy all}; for now an override
   is written in `connections.toml` (see [The connections
   file](/tabletist/connections-file/)).
   A connection that is open keeps reading its files as it did when it
@@ -172,8 +162,8 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   `bookshop_development.billing.invoices`. The schema menu lists the
   attached ones after the files' own. In the connections list the row
   says whether its files are "Read-only" or "Editable", and what it
-  joins: "Joins Bookshop · dev", with "+1", "+2" for the others
-  (`joins bookshop_development` in the Omarchy look). An attached
+  joins:look[: "Joins Bookshop · dev", with "+1", "+2" for the others (`joins bookshop_development` in the Omarchy look)]{all}:look[: "Joins Bookshop · dev", with "+1", "+2" for the others]{mac win linux}:look[: `joins bookshop_development`, with "+1", "+2" for the others]{omarchy}.
+  An attached
   connection is always read-only, even when the files are editable. Its password comes from the keyring, or
   from its [password command](#a-password-from-a-command), as
   the Files connection opens, and its SSH tunnel, if it has one, is
@@ -185,8 +175,7 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   tunnel with TLS **verify-full** checks the server's certificate against
   the tunnel's end on this computer, `127.0.0.1`: it can't be attached
   unless its certificate names `127.0.0.1`. PostgreSQL's still checks the
-  server's own name. In the Omarchy look each row is a Tab stop,
-  Space ticks it and Up and Down move between the rows.
+  server's own name. :look[In the Omarchy look each row is a Tab stop, :key[Space] ticks it and :key[Up] and :key[Down] move between the rows.]{omarchy all}
 - The first time a Files connection needs DuckDB's reader for Excel,
   PostgreSQL, MySQL or SQLite, DuckDB downloads it, and Test says so
   while it does ("Downloading the PostgreSQL reader for DuckDB…"). Once
@@ -197,18 +186,12 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   With **Open read-only** off, a file's table is edited in the grid and
   saved: see [Editing files](/tabletist/editing-files/).
   The box's note says that saving rewrites the whole file, and names
-  the largest file a save would write again: "Editing is on. Changes
-  are kept until you save; saving rewrites the whole file, so orders.csv
-  (1.6 GB) is written again in full." The Omarchy look says it on one
-  line in the warning colour: `[ ] editing on · changes wait for :w,
-  which rewrites the whole file (orders.csv 1.6 gb)`. A `.duckdb` file
+  the largest file a save would write again:look[: "Editing is on. Changes are kept until you save; saving rewrites the whole file, so orders.csv (1.6 GB) is written again in full." The Omarchy look says it on one line in the warning colour: `[ ] editing on · changes wait for :w, which rewrites the whole file (orders.csv 1.6 gb)`.]{all}:look[: "Editing is on. Changes are kept until you save; saving rewrites the whole file, so orders.csv (1.6 GB) is written again in full."]{mac win linux}:look[, on one line in the warning colour: `[ ] editing on · changes wait for :w, which rewrites the whole file (orders.csv 1.6 gb)`.]{omarchy}
+  A `.duckdb` file
   is never written again in full: its tables are changed in place
   ([Edit a .duckdb file](/tabletist/editing-files/#edit-a-duckdb-file)),
-  so with one the note adds "; .duckdb files are changed in place." (on
-  Omarchy `; .duckdb files change in place`), and with only those it
-  says "Editing is on. Changes are kept until you save; .duckdb files
-  are changed in place, in a transaction." (`[ ] editing on · changes
-  wait for :w; .duckdb files change in place, in a transaction`). Agents can query
+  so with one the note adds :look["; .duckdb files are changed in place." (on Omarchy `; .duckdb files change in place`), and with only those it says "Editing is on. Changes are kept until you save; .duckdb files are changed in place, in a transaction." (`[ ] editing on · changes wait for :w; .duckdb files change in place, in a transaction`)]{all}:look["; .duckdb files are changed in place.", and with only those it says "Editing is on. Changes are kept until you save; .duckdb files are changed in place, in a transaction."]{mac win linux}:look[`; .duckdb files change in place`, and with only those it says `[ ] editing on · changes wait for :w; .duckdb files change in place, in a transaction`]{omarchy}.
+  Agents can query
   the files, never change them, and cannot
   hide tables or mask columns on a Files connection. Its **Agents**
   section is closed, and says the access on one line. Agents reach an
@@ -233,8 +216,8 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
   returned_at as text**, **Read 'N/A' as empty** (that value becomes
   NULL in that column) and **Skip returns.csv**; for anything else, such
   as a row with more values than the others or a line of NDJSON that is
-  not JSON, it offers to skip the file. In the Omarchy look `t`, `e` and
-  `s` run them. Each fix is an override under Reading CSV, and the Test
+  not JSON, it offers to skip the file. :look[In the Omarchy look `t`, `e` and `s` run them.]{omarchy all}
+  Each fix is an override under Reading CSV, and the Test
   runs again; it is saved with the connection. A file that cannot be
   opened at all, a file in a folder Tabletist is not allowed to read, or
   a listed file that is gone, still stops the connection from opening:
@@ -243,8 +226,8 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
 - The same banner shows on a table's view when its rows cannot be read
   while you browse: a page, a sort or a filter that reaches a row such
   as 48,112 says which file, row, value and column, in place of the
-  error card, with the same fixes. In the Omarchy look `t`, `e` and `x`
-  run them, and `s` still shows the structure. A fix is saved with the
+  error card, with the same fixes. :look[In the Omarchy look `t`, `e` and `x` run them, and `s` still shows the structure.]{omarchy all}
+  A fix is saved with the
   connection at once and the connection opens again with it: its tabs
   stay and the table reads again. **Skip** closes the table's tab, and
   the table leaves the sidebar. Reset under Reading CSV in the
@@ -267,7 +250,7 @@ and DuckDB files (`.duckdb`). DuckDB reads them, inside Tabletist.
 
 ## Connection URLs
 
-The **URL** tab of the dialog (`u` in the Omarchy look) takes a connection
+The **URL** tab of the dialog:look[ (`u` in the Omarchy look)]{omarchy all} takes a connection
 URL and fills the fields from it. A password in the URL moves to the
 password field.
 
@@ -431,7 +414,7 @@ key's passphrase.
 When you edit a connection whose password is in the keyring, the
 Password field is empty and says it is saved there. To connect without a
 password (a server with trust or peer authentication), put the cursor in
-that field and press Backspace or Delete: the note goes, and the
+that field and press :key[Backspace] or :key[Delete]: the note goes, and the
 connection is saved as needing no password (`password = "none"`), with
 its keyring entry deleted. **Test** then tries the server with no
 password. Type a password instead to replace the saved one.
@@ -515,11 +498,11 @@ server is on.
 - **Tables** is **All**, **All except** or **Only**. With **All except**,
   agents may read every table but the ones listed; with **Only**, the ones
   listed and no others, so that a table made later is hidden too. **Add table…** opens
-  a field for a name, `customers` or `sales.customers`: Enter adds it and
-  leaves the field open for the next, Escape closes the field, and **×**
+  a field for a name, `customers` or `sales.customers`: :key[Enter] adds it and
+  leaves the field open for the next, :key[Esc] closes the field, and **×**
   takes a name out. While a window of the connection is open, the field
-  lists the tables its sidebar has loaded that match what you type: Up and
-  Down move in the list, and Enter, Tab or a click adds the one chosen. A
+  lists the tables its sidebar has loaded that match what you type: :key[Up] and
+  :key[Down] move in the list, and :key[Enter], :key[Tab] or a click adds the one chosen. A
   listed name that the loaded schemas show is not a table is marked **not
   in this database**, and under **All except** agents may not use the
   connection until it is taken out or put right. A name in a schema the
@@ -531,10 +514,10 @@ server is on.
   for strict isolation, use a database user without access.
 - **Masked columns** lists the columns whose values agents get as `•••`.
   **Add column…** opens a field for a table and a column, `orders.email`
-  or `sales.orders.email`, which works as Add table…'s does: Enter adds
-  it, Escape closes the field, **×** takes one out, and one still in the
+  or `sales.orders.email`, which works as Add table…'s does: :key[Enter] adds
+  it, :key[Esc] closes the field, **×** takes one out, and one still in the
   field when you save is added. While a window of the connection is open,
-  the field lists the tables its sidebar has loaded; Enter or a click on
+  the field lists the tables its sidebar has loaded; :key[Enter] or a click on
   one puts it in the field, and the list then shows its columns, which the
   window is asked for. A masked column that the loaded schemas and fetched
   columns show is not in the database is marked **not in this database**,
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS, `check: 24 pages`.

Compare `dist/connections.md` with the page before this task, spaces collapsed. Expected: "Escape" reads "Esc", twice (the agents' Add table… and Add column… fields); nothing else.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/connections.md
git commit -m "Mark the Connections page for each look"
```

### Task 2: Getting started, Speed and security, Download, and Browsing data's recents

**Files:**
- Modify: `docs/src/content/docs/getting-started.md`, `speed-and-security.md`, `download.md`, `browsing-data.md`

- [ ] **Step 1: Mark the pages**

````diff
diff --git a/docs/src/content/docs/browsing-data.md b/docs/src/content/docs/browsing-data.md
index f6fee4d3..c256eab0 100644
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -16,7 +16,7 @@ group the prefix is dropped (`book_covers` shows as `covers`), the group's
 tables stand in from its name, and a line runs along them; the pointer
 over one shows its full name. Groups have
 one level: `book_cover_sizes` sits under `book_` as `cover_sizes`. You can
-also list them flat, with full names. :look[On macOS and Windows, the objects you opened recently are listed above them.]{all}:look[The objects you opened recently are listed above them.]{mac win linux}
+also list them flat, with full names.
 
 Quick open (:key[Mod+P]{omarchy="Ctrl+P"}) finds any
 table or view by name without the sidebar, in this connection or in every
diff --git a/docs/src/content/docs/download.md b/docs/src/content/docs/download.md
index 2d415650..babd7970 100644
--- a/docs/src/content/docs/download.md
+++ b/docs/src/content/docs/download.md
@@ -117,12 +117,12 @@ the binary in `/usr/local/bin` instead, which needs root:
 sudo install -Dm755 tabletist /usr/local/bin/tabletist
 ```
 
-To update, install the new binary the same way: **Settings › Updates**
-(`:update` in the Omarchy look) checks GitHub for a newer version, every
+To update, install the new binary the same way: **Settings ›
+Updates**:look[ (`:update` in the Omarchy look)]{omarchy all} checks GitHub for a newer version, every
 day unless you choose every week or only when you ask, and says when
 there is one. An AppImage, or `tabletist` run from the unpacked archive's
 folder (beside the archive's `tabletist-portable.txt`), installs it
-itself with **Download and install** (`U`) once you choose to restart; a
+itself with **Download and install** :look[(Omarchy: `U`)]{all}:look[(`U`)]{omarchy} once you choose to restart; a
 binary copied elsewhere, as above, is installed again the same way. To
 remove Tabletist, delete the three files.
 
diff --git a/docs/src/content/docs/getting-started.md b/docs/src/content/docs/getting-started.md
index dfea346e..264cb92e 100644
--- a/docs/src/content/docs/getting-started.md
+++ b/docs/src/content/docs/getting-started.md
@@ -27,8 +27,8 @@ first start does.
 ## Add a connection
 
 Open Tabletist. With nothing saved yet, the picker says
-**No connections yet**. Press Cmd/Ctrl+N for a new connection (`n` in the
-Omarchy look).
+**No connections yet**. Press :key[Mod+N]{omarchy="`n`"} for a new
+connection.
 
 <a class="shot" href="/tabletist/assets/images/macos-connections.webp"><img src="/tabletist/assets/images/macos-connections.webp" alt="The connection picker with five saved connections, each tagged with its environment and when it was last used" width="2560" height="1600" loading="lazy"></a>
 
@@ -46,7 +46,7 @@ Omarchy look).
 <a class="shot" href="/tabletist/assets/images/macos-connection-edit.webp"><img src="/tabletist/assets/images/macos-connection-edit.webp" alt="The connection dialog for a production database behind an SSH tunnel, after a test that passed" width="2880" height="1800" loading="lazy"></a>
 
 If you have a connection URL, paste it in the **URL** tab instead and press
-**Fill** (in the Omarchy look, press `u` for **Paste URL**). For example:
+**Fill**:look[ (in the Omarchy look, press `u` for **Paste URL**)]{omarchy all}. For example:
 
 ```text
 postgres://app@db.example.com:5432/shop?sslmode=verify-full
@@ -58,18 +58,16 @@ TLS, SSH tunnels and where passwords are kept are covered in
 ## Find your way around
 
 - **The header** holds a chip for each open connection. Click one to
-  switch, or press Cmd/Ctrl+1 to 9 (Ctrl+Shift+1 to 9 in the Omarchy
-  look). The chip of the connection you are in lists the server's other
-  databases: pick one to switch to it, or Cmd/Ctrl-click it to open it in
+  switch, or press :key[Mod+1 to 9]{omarchy="Ctrl+Shift+1 to 9"}. The chip of the connection you are in lists the server's other
+  databases: pick one to switch to it, or :look[Cmd/Ctrl-click]{all}:look[Cmd-click]{mac}:look[Ctrl-click]{win linux omarchy} it to open it in
   a new window beside this one.
-- **The sidebar** lists the tables and views of one schema. On macOS and
-  Windows the ones you opened recently are on top. Cmd/Ctrl+B shows or
-  hides it.
-- **Quick open** (Cmd/Ctrl+P) finds any table or view by name, from
+- **The sidebar** lists the tables and views of one schema.
+  :key[Mod+B]{omarchy="Ctrl+B"} shows or hides it.
+- **Quick open** (:key[Mod+P]{omarchy="Ctrl+P"}) finds any table or view by name, from
   anywhere in the window.
 - **Tabs** hold the tables and SQL editors you have open.
 - **The row panel** on the right shows every field of the selected row.
-  Cmd/Ctrl+Shift+R shows or hides it.
+  :key[Mod+Shift+R]{omarchy="Ctrl+Shift+R"} shows or hides it.
 
 Press `?` for a list of the keys, when no text field has the keyboard and
 no dialog is open. They are described in
diff --git a/docs/src/content/docs/speed-and-security.md b/docs/src/content/docs/speed-and-security.md
index 05eea28d..2e764f3e 100644
--- a/docs/src/content/docs/speed-and-security.md
+++ b/docs/src/content/docs/speed-and-security.md
@@ -14,7 +14,7 @@ details.
 Tabletist is written in Rust and draws its own window, so there is no
 browser inside. Connecting, queries, exports and downloads run away from
 the window, so it keeps answering while the database works, and
-Cmd/Ctrl+. (Ctrl+C in the Omarchy look) cancels a running query.
+:key[Mod+.]{omarchy="Ctrl+C"} cancels a running query.
 
 Sorting, filtering and paging are done by the server, and only the page
 you look at comes over the network, so a table of millions of rows opens
````

- [ ] **Step 2: Check**

Run: `npm run check`
Expected: PASS. Against the pages before: `dist/getting-started.md` reads "Press Cmd/Ctrl+N (`n` in the Omarchy look) for a new connection." in place of "Press Cmd/Ctrl+N for a new connection (`n` in the Omarchy look)."; `dist/download.md` reads "**Download and install** (Omarchy: `U`)", as Settings window does, where it said `(`U`)` with no look; `dist/speed-and-security.md` has no difference. The sentence on the objects opened recently is gone from `dist/getting-started.md` and `dist/browsing-data.md`.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/getting-started.md docs/src/content/docs/speed-and-security.md docs/src/content/docs/download.md docs/src/content/docs/browsing-data.md
git commit -m "Mark Getting started, Speed and security and Download for each look"
```

### Task 3: Check by eye, then the pull request

Not a test: in headless Chromium (`playwright-core`, `executablePath: '/usr/bin/chromium'`, outside the repository), with `npx astro preview --port 4329`:

1. Each of the four looks on the four pages: the words of another look left in a view are about systems (the Keychain, the Dock, the OpenSSH agent, Super+Space on Omarchy); no Cmd or Return outside macOS, no Ctrl in macOS's keys; no space before a full stop or a comma where a passage is hidden.
2. The Omarchy look's reading: no sentence leans on one it hides.
3. No console error, and without JavaScript the reading with every look written out.

Stop the preview after. Screenshots stay out of the repository. Commit this plan and the spec, push, and open the pull request against `main`.
