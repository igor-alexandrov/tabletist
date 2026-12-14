# Keeping SQL scripts

Quitting, closing a connection or closing a tab by accident never costs
someone a query they wrote. Saved, named queries are another matter
(igor-alexandrov/tabletist#195).

## Today

- `session.json` keeps table tabs (`Kept::of` leaves SQL editors out). A
  normal quit, a crash and closing a connection lose every script.
- Only an update's Restart now keeps the editors, in `relaunch.json`, for
  one launch.
- A window remembers the SQL editors closed in it with a script
  (`Workspace::recent_sql`, eight, this run only) and the start screen
  offers them. The start screen shows only with no tab open, so there is no
  way back to one while another tab is open, and none to a table tab.
- `ReopenClosedTab` has its keys and nothing answers them.

## Part 1: editors come back

**Where.** `scripts.json` in the state folder, a file of its own beside
`session.json`. Typing writes it often and `session.json` stays as it is; an
older version that rewrites `session.json` cannot drop it; and the file that
holds what someone wrote is one file to look at or delete. It is written as
every state file is: atomically, readable by the account alone (0600 on
Unix, the profile's own folder on Windows), on the backend.

**What.** Each open window, in the bar's order: its connection, its
database, its editors (number, text, whether its runs may write, place
among the window's tables and editors) and the tab in front. And for each
saved connection, the editors of its windows that closed and were not
opened since. Not kept: results, the undo history, and a block the
assistant suggested that nobody accepted, which is no part of the script
until it is (a run leaves it out; a restored script could not).

**Who gets them.** An editor is kept for exactly one window, so none comes
back twice and none is lost:

1. At launch each window that opens takes the editors kept of the window of
   its connection and database, in the bar's order, then of its connection.
2. Those of windows that do not open (On launch shows Connections, or the
   app crashed before `session.json` had them) go to their connection.
3. A connection opened from Connections takes everything kept for it, of
   every window and database: a script is the person's, as it already is
   through Switch database. Numbers that meet are counted on.
4. A window opened beside another on a second database takes nothing.

**Which setting.** **Restore tabs and filters** (`startup.restore_tabs`).
Off, no editor comes back, and nothing of them is kept: the file is
deleted. The query history's own setting does not govern it: that is a
record of what ran, this is the work that is open. An update's Restart now
restores as it did, whatever the setting says, from `relaunch.json`, whose
contract does not change; where it has a window's editors, those win.

**When.** Two seconds after a change at most, and at quit. A crash costs
the last two seconds. A frame compares the open editors with what was sent
last, without copying them, and asks for a frame when a save is due: an
idle app draws nothing for it.

**Size.** A script over 1 MB is not kept, and a toast says so once when it
gets there: "Query 2 is over 1 MB: it will not be kept when Tabletist
quits." The others are kept. It can still be reopened after its tab closes,
in this run.

**Writes.** Nothing runs on its own. A run's mode is still worked out from
the session (`Workspace::run_mode`): read-only on production, on a
read-only connection and on files. On top of that an editor kept as
read-write comes back read-only where its connection's environment opens
its editors read-only, so making the connection less strict later does not
bring a forgotten read-write tab with it. Elsewhere it keeps its mode: the
person chose it for that script, and the New tabs setting is about new
ones.

**Deleting.** Deleting a connection forgets its editors, as its tables. One
deleted from `connections.toml` by hand goes at the next write. Nothing is
written while `connections.toml` cannot be read, as with `session.json`.

**Files of other versions.** No file is no editors. Keys this version does
not know are kept and written back: the file's, and those of a connection's
kept editors until they are opened. A part that cannot be read costs
itself, and a connection's is written back as it was.

**Privacy.** The app's log gets no script: `Debug` prints lengths, and a
part that cannot be read is logged without the parser's words, which can
quote it.

**Two copies of the app** share the file as they share `session.json`: the
last to write wins. Not solved here.

## Part 2: Reopen closed tab

**What it remembers.** The last 20 SQL editors with a script (number, text,
mode) and the last 20 tables and views (view, sort, filter) closed in a
window, counted apart so that closing tables pushes no script out. `Workspace::recent_sql` becomes this list, so the start screen and
the key agree. An empty editor, History and Agents are not remembered, nor
is a preview the next click replaced. For this run only: what is still open
survives a quit, what was closed on purpose does not go to disk.

**What it does.** The last one closed comes back, at the place it had, in
front. Again, the one before it.

- The connection was closed: the list waits for it, in memory, and is there
  when it opens again. Deleting the connection drops it.
- The window is on another database: its tables of the first are passed
  over and stay in the list. Scripts come back on any.
- The table is open again: that tab is shown, as it is.
- The table was dropped: its tab opens and shows the server's error, as a
  table restored at launch does.
- Edits that were discarded to close the tab stay discarded.
- Clear on the start screen takes the editors off its list, as before, and
  the key still brings them back: a click there loses no script.
- A table comes back pinned, a preview too: the next click does not replace
  what was asked for.

**Where.** Shift+Cmd+T on macOS, Ctrl+Shift+T on Windows, on classic Linux
and in the Omarchy look, where `u` on the start screen does it too. Also
File › Reopen Closed Tab and quick open. Where nothing is left to reopen
they are dimmed or missing, and the key does nothing.

## Tests

Quit and restore through the files; a crash (the timed save alone); an
older `session.json` and no `scripts.json`; a newer file's keys; production
and a read-only connection; two windows of one connection; the setting off;
a deleted connection; the size limit; an unaccepted suggestion; a relaunch
with both files; and both kinds of tab reopened, in their place, across a
closed connection and a switched database, by key in every look.
