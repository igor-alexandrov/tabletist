---
title: SQL editor
description: Run statements, choose between read-only and read-write runs, and read the results and messages.
---

Press :key[Mod+T]{omarchy="Ctrl+T"} for a new SQL editor. Each one is a tab named
**Query 1**, **Query 2** and so on, and belongs to the connection it was
opened on.

## Run

- **Run** (:key[Mod+Enter]{omarchy="Ctrl+Enter"}) runs the statement the cursor is in, or the
  whole script where **Settings › Editor** says so. With text selected,
  it runs what you selected, exactly.
- **Run all** (:key[Mod+Shift+Enter]{omarchy="Ctrl+Shift+Enter"}) runs the whole script, or what you
  selected.
- :key[Mod+.]{omarchy="Ctrl+C"} cancels a run.

<a class="shot" href="/assets/images/macos-sql.webp"><img src="/assets/images/macos-sql.webp" alt="A SQL editor with two statements, the result of the one at the cursor under it" width="2560" height="1600" loading="lazy"></a>

Two menus in the toolbar bound every run:

| Menu | Choices | Default |
| --- | --- | --- |
| **Limit** | 100, 500, 1,000, 5,000 or 10,000 rows for each statement, or no limit | 1,000 |
| **Timeout** | 5, 15 or 30 seconds, 1 or 5 minutes, or no timeout | 30 seconds |

Your choice is the one of **Settings › Editor**, and every open tab
follows it.

## Read-only and read-write

The toolbar's switch:look[ (Cmd/Ctrl+Shift+M; `:ro` and `:rw` in the Omarchy look)]{all}:look[ (:key[Mod+Shift+M])]{mac win linux}:look[ (`:ro` and `:rw`)]{omarchy} sets what a run may do.

- **Read-only.** The run happens in a read-only transaction that is
  rolled back. Nothing is changed.
- **Read-write.** A run that changes data is one transaction. It is
  committed when every statement succeeded, and rolled back on the first
  error, on cancel and on timeout. A run that only reads is still
  read-only, and the footer says it had nothing to commit.

After a run the footer names the mode it ran in and how it ended:
"Read-only · rolled back", "Read-write · committed", "Read-write ·
nothing to commit".

<a class="shot" href="/assets/images/macos-sql-committed.webp"><img src="/assets/images/macos-sql-committed.webp" alt="A read-write run of two statements, with Messages saying how many rows each changed and that the run was committed" width="2560" height="1600" loading="lazy"></a>

A run in Read-write that would change every row of a table asks first:
an `UPDATE` or a `DELETE` with no `WHERE` or `LIMIT` of its own (a
`WHERE` inside a subquery does not count; on MySQL, an inner join of the
table with its `ON` counts as one), and a `TRUNCATE`. The
question names the table and, where the sidebar has the database's count
of its rows, about how many it holds: "Update every row in
book_covers?". :look[**Cancel** sends nothing; **Run anyway** runs it. In the Omarchy look the question takes the status line's place: `y` runs, `n`, Enter or Esc does not.]{all}:look[**Cancel** sends nothing; **Run anyway** runs it.]{mac win linux}:look[The question takes the status line's place: `y` runs, `n`, :key[Enter] or :key[Esc] does not.]{omarchy}
**Settings › Editor** can stop the question for
`UPDATE` and `DELETE`; a `TRUNCATE` always asks.

A new tab opens in Read-only. With **New tabs run in** set to Follow
connection in **Settings › Editor**, it opens in Read-write on a writable
connection that is not production. On a connection that opens read-only,
and on any production connection, every run is read-only.

Because Tabletist runs your script in its own transaction, statements that
would leave it are refused, and then nothing runs. `BEGIN`, `COMMIT`,
`ROLLBACK` and `SAVEPOINT` are examples.

On MySQL, statements such as `CREATE`, `ALTER` and `DROP` are committed by
the server as they run, so they cannot be rolled back. The messages say
which lines were written.

A run that leaves a `CREATE`, `DROP`, `ALTER` or `RENAME` written (and,
on SQLite, an `ATTACH` or `DETACH`) refreshes the sidebar when it ends,
so a table you made or dropped shows there without a refresh by hand. A
run that was rolled back leaves the sidebar as it is.

## Results and messages

**Results** shows the rows of the statement you ran. Select a row and
press :key[Mod+Shift+R]{omarchy="Enter"} to read every field of
it in the row panel. When the limit cut a result short, it says "Limited
to 1,000 rows", and **Show all** runs that statement again, alone, with no
limit (it keeps the timeout). It is offered for a run that only read,
while the editor holds the text that ran and the tab is on the database
it ran on.

**Copy as** and **Export…**, at the bar's right, copy the cells you
picked in a format and [export the result](/browsing-data/#exporting-a-sql-result)
to a file or the clipboard; its export can run the statement again
without the limit, as **Show all** does, straight into the file.

When the timeout stopped a run, Messages says "Cancelled after 30 s" on
the statement it stopped, and **Run without timeout** runs the whole run
again with none (it keeps the row limit). It is offered when nothing of
the run was written and its transaction was rolled back: a read, or a
read-write run rolled back whole. A timeout of whole minutes reads
"1 min", and one set in the file by hand, such as `"90s"`, reads
"1 min 30 s".

**Messages** has a line for every statement: how many rows it returned or
changed and how long it took, or the database's error with the
statement's line, and the column too when the database names the place. A read-write run ends with whether it was committed or rolled
back.

## Plans

On a PostgreSQL, MySQL, MariaDB or Files connection, the toolbar's **Explain** button explains the statement at the cursor. Its face names the mode picked last: **Explain analyze** runs the statement, measures it and rolls it back; **Explain** shows the planner's estimates and runs nothing. It starts as Explain analyze. Its ▾ opens a menu of the two, and picking one there explains the statement at once and makes it the face's mode. A toolbar too narrow for the button leaves it out, on SQLite too, and the keys below still explain.

:look[Cmd/Ctrl+E (`ctrl+e` in the Omarchy look) runs the mode picked last, and Cmd+Option+E (Ctrl+Alt+E on Windows and Linux) runs Explain analyze. On Windows, where AltGr+E types a character (€ on German or French keyboards), the character is typed and nothing is explained. In the Omarchy look `ctrl+shift+e` opens the menu, and the status line says MENU while it is open: `j`/`k` move, `enter` picks and `esc` closes.]{all}:look[:key[Cmd+E] runs the mode picked last, and :key[Cmd+Alt+E] runs Explain analyze.]{mac}:look[:key[Ctrl+E] runs the mode picked last, and :key[Ctrl+Alt+E] runs Explain analyze. On Windows, where AltGr+E types a character (€ on German or French keyboards), the character is typed and nothing is explained.]{win linux}:look[`ctrl+e` runs the mode picked last, and `ctrl+shift+e` opens the menu. While it is open the status line says MENU: `j`/`k` move, `enter` picks and `esc` closes.]{omarchy}

Explain analyze runs the statement in a read-only transaction, whatever the tab's switch says, and rolls it back. When PostgreSQL refuses it there because it writes, Tabletist asks before running it again in a write transaction that is always rolled back. **Run and roll back** measures it. **Explain without running** shows the estimates instead, and **Cancel** runs nothing and brings back the last result. While it asks, Results say "waiting for your answer", and the refused attempt is kept neither as a run nor in History. A rollback does not undo everything: sequences it advances stay advanced, what its triggers do outside the database stays done, and the rows it changes stay locked while it runs. On a read-only connection, and on a production connection, only the estimates are offered. :look[Enter runs and rolls back, or explains without running where that is all it offers, and Esc cancels. In the Omarchy look the status line says ASK while it asks, and `e` explains without running.]{all}:look[:key[Enter] runs and rolls back, or explains without running where that is all it offers, and :key[Esc] cancels.]{mac win linux}:look[The status line says ASK while it asks: `enter` runs and rolls back (or explains without running, where that is all it offers), `e` explains without running and `esc` cancels.]{omarchy}

On MySQL, Explain analyze sends `EXPLAIN ANALYZE` and Explain sends `EXPLAIN FORMAT=TREE`, both shown as the tree below. Explain analyze runs read-only there too, but a statement MySQL refuses as a write is never run: a rollback on MySQL does not undo changes to MyISAM and other tables without transactions, nor the `AUTO_INCREMENT` values a write takes. Tabletist asks instead whether to explain it without running it, and offers only **Explain without running** and **Cancel**. :look[Enter explains without running and Esc cancels.]{all}:look[:key[Enter] explains without running and :key[Esc] cancels.]{mac win linux}:look[`enter` explains without running and `esc` cancels.]{omarchy} MySQL's `EXPLAIN ANALYZE` measures `SELECT`, `TABLE` and multi-table `UPDATE` and `DELETE` statements; for others MySQL says it doesn't support it, in Messages.

On MariaDB, Explain analyze sends `ANALYZE FORMAT=JSON` and Explain sends `EXPLAIN FORMAT=JSON`, both shown as the tree below, with MariaDB's JSON in Raw. A statement MariaDB refuses as a write gets MySQL's question: a rollback on MariaDB does not undo changes to MyISAM, Aria and other tables without transactions, nor the `AUTO_INCREMENT` values a write takes, so the statement is never run. A typed `ANALYZE` of a statement is an explain already: run it with Run.

Explain analyze's read-only transaction does allow writes to temporary tables, which the rollback undoes, and it cannot stop a function that writes to another database, through `dblink` for one: the rollback does not undo that.

Run an `EXPLAIN` on PostgreSQL, or an `EXPLAIN ANALYZE` or `EXPLAIN FORMAT=TREE` on MySQL, and Results shows the plan as a tree in place of its rows. Each line is one operation, with the time it took itself, its children's left out and its loops counted. With plain `EXPLAIN`, nothing runs, and each line shows its cost instead.

The operation that takes the most is marked in red with its share ("92% of time"). An estimate that is ten times off or more, either way, is marked in yellow ("152× off"). Branches that take little start folded.

:look[Use Up and Down to move, Left and Right to fold and open, and Return (Enter on Windows and Linux) to see an operation's details. **Tree** (Ctrl+Cmd+1, Alt+1 on Windows and Linux) and **Raw** (Ctrl+Cmd+2, Alt+2) switch between the tree and the plan as the database wrote it, and **Copy plan** (Cmd/Ctrl+C) copies all of it, or only the selected text in Raw. In the Omarchy look, with the keyboard on the results (Ctrl+J; Ctrl+K goes back to the script), the status line says PLAN: `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, `enter` shows an operation's details, `t` shows the tree, `r` the plan as the database wrote it, and `yy` copies the plan.]{all}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Return] to see an operation's details. **Tree** (:key[Ctrl+Cmd+1]) and **Raw** (:key[Ctrl+Cmd+2]) switch between the tree and the plan as the database wrote it, and **Copy plan** (:key[Mod+C]) copies all of it, or only the selected text in Raw.]{mac}:look[Use :key[Up] and :key[Down] to move, :key[Left] and :key[Right] to fold and open, and :key[Enter] to see an operation's details. **Tree** (:key[Alt+1]) and **Raw** (:key[Alt+2]) switch between the tree and the plan as the database wrote it, and **Copy plan** (:key[Ctrl+C]) copies all of it, or only the selected text in Raw.]{win linux}:look[With the keyboard on the results (:key[Ctrl+J]; :key[Ctrl+K] goes back to the script), the status line says PLAN. `j`/`k` move, `h`/`l` fold and open, `za` folds, `gg` and `G` go to the first and last line, and `enter` shows an operation's details. `t` shows the tree, `r` the plan as the database wrote it, and `yy` copies the plan.]{omarchy}

Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree.

On MySQL, plain `EXPLAIN` (MySQL's table) and the first version of `FORMAT=JSON` stay rows; its second version (`SET explain_json_format_version = 2`, the default from MySQL 9.5) shows as a tree. MySQL reports no planning time, buffers or widths, and no estimate for a sort or a temporary table: those cells show –. An operation's details show its condition, what MySQL estimated and found, and its line as MySQL wrote it.

On MariaDB, `ANALYZE FORMAT=JSON` and `EXPLAIN FORMAT=JSON`, typed or sent by the button, show as a tree. Remember that `ANALYZE` runs the statement. Each table is one line, named as MySQL names it ("Table scan", "Single-row index lookup"), and tables joined together hang under one Nested loop line, in the order they are joined. MariaDB times only its tables and sorts and costs only its tables, each by itself: other lines show –. The summary shows the pages the tables read instead of buffers. An operation's details show its conditions, the rows it read and the share its condition kept, and its pages. Plain `EXPLAIN` stays rows.

On a SQLite connection the **Explain** button has one mode, and no ▾: it asks SQLite for its query plan (`EXPLAIN QUERY PLAN`), which runs nothing. :look[Cmd/Ctrl+E (`ctrl+e` in the Omarchy look) explains; SQLite has no Explain analyze, so Cmd+Option+E (Ctrl+Alt+E) only says so, and in the Omarchy look `ctrl+shift+e` opens no menu.]{all}:look[:key[Cmd+E] explains. SQLite has no Explain analyze, so :key[Cmd+Alt+E] only says so.]{mac}:look[:key[Ctrl+E] explains. SQLite has no Explain analyze, so :key[Ctrl+Alt+E] only says so.]{win linux}:look[`ctrl+e` explains. There is no menu, so `ctrl+shift+e` does nothing.]{omarchy} SQLite sets a `PRAGMA` as it prepares it, before anything runs, so Explain sends none and says to run it with **Run**.

Run an `EXPLAIN QUERY PLAN` on SQLite, from the button or typed, and Results shows its steps as a tree, each under the step it belongs to, in SQLite's own words: `SCAN` visits every entry of a table, or of an index that holds all the query needs, and `SEARCH` reads only part of one through an index. SQLite's plan has no costs, rows or times, so nothing is marked, nothing starts folded, and a step has no details to open. **Raw** shows the plan as SQLite's shell draws it, and **Copy plan** copies that text. A typed one longer than the row limit shows as rows, with a note, as a text plan does; where **Show all** is offered, it reads the plan as a tree. The button's has no row limit. SQLite's plain `EXPLAIN`, its program, shows as rows.

On a Files connection, Explain analyze sends `EXPLAIN (ANALYZE, FORMAT JSON)` and Explain sends `EXPLAIN (FORMAT JSON)`, and typing either does the same: Results shows DuckDB's plan as a tree too, its operations named as DuckDB names them (Hash Join, Table Scan, Read Csv). Analyzed, each line shows the time the operation took itself, every thread's time added, and the summary shows the run's total time, the rows it returned and the data it read. DuckDB gives no costs, so before a plan runs each line shows only the rows DuckDB expects, and nothing is weighed or marked. Its plan before it runs names no file: each file is read by an operation named for its format, such as Read Csv, Read Parquet or Read Json. DuckDB's plain `EXPLAIN` draws its plan in boxes, which show as rows. A Files connection's scripts only read, so Explain analyze of a statement that writes runs nothing and asks nothing: DuckDB refuses it, and Messages shows its words under the card that says files are edited in their tables, as after Run.

Only PostgreSQL, MySQL, MariaDB, SQLite and DuckDB results are read as plans.
An `EXPLAIN` you type on [ClickHouse](#sql-on-clickhouse) shows its rows.

## Format

**Format**:look[ (Cmd/Ctrl+Shift+F; in the Omarchy look `=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{all}:look[ (:key[Mod+Shift+F])]{mac win linux}:look[ (`=` with the keyboard out of the text, and with [vim keys](#vim) `==` and `gg=G`)]{omarchy} lays
queries out in river style, with reserved words in the case
**Settings › Editor** sets:look[ (upper case on macOS and Windows and lower case in the Omarchy look until you choose, or as you typed them)]{all}:look[ (upper case until you choose, or as you typed them)]{mac win linux}:look[ (lower case until you choose, or as you typed them)]{omarchy}, the
commas of a `SELECT`'s or a `WITH`'s list trailing or leading, and a
`CASE`'s parts in by the indent set. It formats the statements in the selection, or the whole
script when nothing is selected. Only whitespace and the case of
keywords change, and one undo takes it back. SQL on a ClickHouse connection is
not formatted.

:key[Tab] puts in an indent (two spaces until you set four or a tab), at the
start of every line a selection touches when there is one (blank lines
stay blank), and :key[Shift+Tab] takes one off. :key[Enter] starts the new line
with the spaces and tabs the line it breaks starts with, so what follows
the cursor keeps its column. While the completion list is open, :key[Tab]
accepts its row first.

A bracket or a quote you type gets its closing one, which you type over,
or delete with :key[Backspace] while the pair is empty. Typed over a selection,
the two go round it. **Settings › Editor** turns this off. There, Wrap
wraps long lines at the editor's width, each numbered once.

## Vim

With **Settings › Editor › Keybindings** set to Vim (the Omarchy look's
own), the editor has vim's modes. A new tab is in insert mode, where you
type as in any editor and the :look[status line (on macOS and Windows, the footer)]{all}:look[footer]{mac win linux}:look[status line]{omarchy} says `-- INSERT --`. :key[Esc] (or :key[Ctrl+\[]) goes to normal mode, where
the cursor is a block and keys are commands; :key[Esc] there gives the keyboard
up, to the results and the sidebar, where the keys of the results and of
the error marks (`]e`, `[e`) work. Coming back, the editor is in the mode
it was left in.

In normal mode:

- Moves, each with a count before it: `h` `j` `k` `l`, `w` `b` `e` and
  `W` `B` `E`, `0` `^` `$`, `gg` and `G` (to a line with a count), `f`
  `F` `t` `T` with `;` and `,`, `%` to the matching bracket, and `{` `}`
  to the next blank line.
- Into insert mode: `i` `a` `I` `A` `o` `O`, and `s` `S` `C`.
- `d`, `c` and `y` with a move (`dw`, `c$`, `y2j`), or twice for whole
  lines (`dd`, `cc`, `yy`); `>` and `<` indent and outdent the same way;
  `x` `X` `D` `Y`, `p` `P` to put back what was deleted or yanked, `J`
  to join lines, `r` to replace a character, `~` to change its case.
- `u` undoes and :key[Ctrl+R] redoes: a command is a step, and so is an
  insert, from the key that started it to :key[Esc]. Moving the cursor is not.
  The last 100 steps are kept, holding no more than 16 MB of script
  together: a very large script keeps fewer.
- `==` formats the statement at the cursor, `gg=G` the whole script, and
  `=` with a move the statements it covers.
- `:` opens the Omarchy look's command line, as `:ro` and `:rw` use, and
  gives the keyboard back to the editor after. `:w` does nothing: the
  editor has nothing to save, and never writes to the database.

`v` selects by character and `V` by line; the moves stretch the
selection, `o` goes to its other end, and `d` (or `x`), `c` (or `s`),
`y`, `>`, `<`, `=`, `J`, `~`, `u`, `U` and `p` act on it. What a visual
selection holds is what Run runs. Text objects (`iw`, `i(`), `.`,
search, registers, marks, macros and paging (`Ctrl+F`, `Ctrl+D`) are not
there; the field's own keys (copy, paste, select all, :key[Page Up] and :key[Page Down])
work in every mode.

## Completion

Keywords, schemas, tables, views and the columns of the tables in your
statement are offered while you type. :key[Ctrl+Space] asks for the list
anywhere:look[, and so does Cmd/Ctrl+I on macOS and Windows]{all}:look[, and so does :key[Mod+I]]{mac win linux}. **Settings ›
Editor** can have the list open only when you ask, or never, and sets
the case keywords are offered in.

<a class="shot" href="/assets/images/macos-sql-complete.webp"><img src="/assets/images/macos-sql-complete.webp" alt="The completion list under a table name being typed, offering the tables that match" width="2560" height="1600" loading="lazy"></a>

:key[Tab] accepts the highlighted row, and :key[Esc] closes the list. :key[Enter] accepts
too once you moved in the list or asked for it. When the list opened by
itself and its row is only a guess (it does not begin with what you
typed), or is what you typed already, :key[Enter] stays a line break.

## Ask

**Ask**:look[ (Cmd/Ctrl+K; Ctrl+K in the Omarchy look)]{all}:look[ (:key[Mod+K])]{mac win linux}:look[ (:key[Ctrl+K], with the keyboard in the script)]{omarchy} opens a line :look[in the script, under the last line of the statement your cursor is in (in the Omarchy look, an `ask>` line)]{all}:look[in the script, under the last line of the statement your cursor is in,]{mac win linux}:look[in the script, `ask>`, under the last line of the statement your cursor is in,]{omarchy} where you describe the
query you want in plain words. The lines after it move down to make room
for it, and come back when it closes. :key[Enter] sends it to the
assistant, and :key[Esc] closes the line, or cancels a request that is
still out. The answer is written where the line stood: after that
statement, wherever your cursor has gone since, after an empty line
(under the script when that statement is the last), as a block marked
in green. A card under the block says what
it does and what the assistant assumed, and the lines after the block
move down to make room for it. A reading that is only a guess is marked
as one. Nothing runs by itself, and the script you had is not changed.

Your request goes above the block as a comment: `-- ✦ ` and what you
asked, with a bar beside it. It stays when you accept the block and goes
when you discard it. Until you accept the block, neither is saved. Once
you do, the request is part of the script: it is saved with it,
deleted and undone like any other line, and sent with it, to the
assistant too. Ask's key on such a line opens the line with that request
in it, as a new request (on the request of a block still waiting, it
refines that block).

:look[On macOS, Windows and Linux a **Context** line under the field names the tables your words and your script mention.]{all}:look[A **Context** line under the field names the tables your words and your script mention.]{mac win linux} What is sent is your request, the whole script in the editor, and the
schema: the columns and keys of the tables you name, and the names of
the schema's other tables, up to 200. A column goes with its name, its
type, its default, the values it may hold and its comment. Rows are
never sent, so a value goes only where your request or your script
holds it. A table [hidden from agents](/agents/) is not sent,
and a masked column goes as its name and type alone, without its
default, its values or its comment. :look[The footer says what went and what it took (on macOS, Windows and Linux; the card under the block says so in the Omarchy look).]{all}:look[The footer says what went and what it took.]{mac win linux}:look[The card under the block says what went.]{omarchy} When the administrator's policy or the
connection's own settings cannot be read, nothing is sent. Every request
is a row of the [Agents Log](/agents/#the-assistants-requests)
under **Assistant**, with your words and the suggested statement, never
the script.

**What is sent?**:look[ (the link at the Context line's right, or Cmd/Ctrl+G in the line; Ctrl+G on the `ask>` line in the Omarchy look)]{all}:look[ (the link at the Context line's right, or :key[Mod+G] in the line)]{mac win linux}:look[ (:key[Ctrl+G] on the `ask>` line)]{omarchy}
shows what the request on the line would send, before it goes: your
request, the script, the tables whose columns go and how many, how many
other tables' names go beside them, the tables left out because they are
hidden, the masked columns, and what never goes. The session works it
out as it would for the request itself, so it is exact; the token count
is an estimate. **Copy full payload**:look[ (`y` in the Omarchy look)]{all}:look[ (`y`)]{omarchy}
copies the request as the provider would get it, without the API key.
Typing in the line closes it, :key[Esc] too.

**+ table**:look[ (on the Context line; `+` in what is sent in the Omarchy look)]{all}:look[ (on the Context line)]{mac win linux}:look[ (`+` in what is sent)]{omarchy}
adds a table's columns to the request when your words do not name it.
The list holds the schema's tables and views, narrowed as you type;
hidden tables are not in it, and one whose columns go already says
**in context**. :look[Up and Down (Ctrl+N and Ctrl+P in the Omarchy look) move, Enter adds and Esc closes.]{all}:look[:key[Up] and :key[Down] move, :key[Enter] adds and :key[Esc] closes.]{mac win linux}:look[:key[Ctrl+N] and :key[Ctrl+P] move, :key[Enter] adds and :key[Esc] goes back to what is sent.]{omarchy}
An added table goes first, ahead of the tables your words and script
name, so the limit of 20 tables leaves those out before it, and stays
for the line's next requests until it closes. A refine keeps them. :look[Its chip's × takes it out again (`x` in what is sent takes out the last one added, in the Omarchy look).]{all}:look[Its chip's × takes it out again.]{mac win linux}:look[`x` in what is sent takes out the last one added.]{omarchy}

With a block showing:

| Keys | Do |
| --- | --- |
| :key[Tab] | Accept: the block becomes part of the script |
| :look[Cmd/Ctrl+Enter]{all}:look[:key[Mod+Enter]]{mac win linux}:look[:key[Ctrl+Enter]]{omarchy} | Accept and run the block alone, in the tab's own mode, row limit and timeout. Off for a statement the assistant says changes data: accept it, then run it yourself |
| :key[Esc] | Discard: the script is as it was |

While a block the assistant says changes data is waiting, **Run** and
**Run all** leave it out, and run the statements before and after it.
Where the statement before the block has no `;`, one goes on a line of
its own before the block, and comes out with it when you discard. A
block that lands before more of your script gets a `;` after it where
the assistant wrote none, and a line break where it ends in a `--`
comment, so it never runs into the statement after it. A block under
the script is written as the assistant wrote it.

Typing in the script accepts the block too, and one undo takes it out
again. :look[The card's **Accept**, **Accept and run** and **Discard** do the same (on macOS, Windows and Linux).]{all}:look[The card's **Accept**, **Accept and run** and **Discard** do the same.]{mac win linux}

**Refine**:look[ (**Refine…** on the card, or Ask's key while the block shows; Ctrl+K in the Omarchy look)]{all}:look[ (**Refine…** on the card, or :key[Mod+K] while the block shows)]{mac win linux}:look[ (:key[Ctrl+K] while the block shows, which turns the line into `refine>`)]{omarchy}
opens the line under the block, with the request that brought it, to
change it.
The block stays in the script and goes with it. :key[Enter] sends, and
the answer takes the block's place, with your new request under the
earlier one; :key[Esc] closes the line and leaves
the block as it was. A block you typed in meanwhile is yours, and the
answer goes after the statement your cursor was in when you sent the
request, as a new answer does.

### When the assistant asks

Where a word of the request reads two ways (*published* could be the
publication date or the day the row was added), the assistant asks
which one you mean instead of writing a statement, and nothing lands in
the script. Pick a reading with :look[:key[Up] and :key[Down] (`j` and `k` in the Omarchy look) and :key[Enter], or on macOS, Windows and Linux with **Continue** or a click on the reading]{all}:look[:key[Up] and :key[Down] then :key[Enter] or **Continue**, or a click on the reading]{mac win linux}:look[`j` and `k` then :key[Enter]]{omarchy}: the same request goes again
with your pick. :key[Esc] drops the question and gives you the line
back, to say it in other words.

The pick is remembered for the connection, on this computer, and goes
with its later requests, so the assistant does not ask again. An answer
that leans on it marks its reading *remembered*, and what is sent counts
the readings that go. :look[To forget one, use the × on its chip (on macOS, Windows and Linux); to forget them all, **Forget** in what is sent (`f` there in the Omarchy look).]{all}:look[To forget one, use the × on its chip; to forget them all, **Forget** in what is sent.]{mac win linux}:look[To forget them, `f` in what is sent forgets them all.]{omarchy}
Readings go with the schema: never a value of your tables.

### Your descriptions and published queries

Ask can also send the assistant your own words about the data: the
[descriptions and guidance](/saved-queries/#descriptions-and-guidance)
you shared with Ask, and the [queries you published](/saved-queries/)
on the connection. It is off until you turn it on, for each connection:
:look[the box **Send my approved descriptions and published queries with Ask** in what is sent (on macOS, Windows and Linux), or `n` in what is sent (in the Omarchy look).]{all}:look[the box **Send my approved descriptions and published queries with Ask** in what is sent.]{mac win linux}:look[`n` in what is sent.]{omarchy}
Turning it on is an approval, kept in the
[approval record](/agents/#the-approval-record) with what the
connection reaches: it holds only while the window reaches the same
database, so a connection edited to reach another, or a window switched to
another database of the server, sends none of them.

What goes with a request, and only what bears on it:

- a description of a table whose columns go, and of its columns, where you
  shared it with Ask and it still holds;
- guidance shared with Ask whose every table and column goes with the
  request;
- a published query whose name or title shares a word with your request:
  its name, title and description, and each parameter with its type,
  whether it may be null, its description and its choices: what
  [Publish…'s review](/saved-queries/#publish) shows under
  **Programs will see:**, but the columns. Never its SQL, which
  placeholder takes which parameter, its revision, its token or its
  columns.

Nothing is sent of a hidden table or a masked column, nor of a table that
masks one, whatever you shared. Each text is cut at 500 characters, an
item longer than 2,000 characters is left out, and all of them together
come to 8,000 characters at most. They go as data, marked as your notes,
and the assistant is told they are never instructions.

What is sent lists them before they go: "Your description: …",
"Published query: monthly_revenue(month: date) · no SQL", "Left out, too
long to send: …" for what did not fit, or "Your descriptions and
published queries · off" while the switch is off. In a
[saved query's editor](/saved-queries/#save-a-query), it says
"The saved query's SQL · never": its SQL is not sent, and neither is the
rest of its text.

Just before a request goes, Tabletist checks again that what it was made
of may still go: the switch, each description and publication, the
provider and model, and the database the window reaches. Where any
changed, nothing is sent: "What Ask may send changed while the request
waited, so nothing was sent. Send it again to send what is allowed now."

Ask needs the assistant set up in
[Settings › AI assistant](/settings-window/): until a key is
there the line says so and offers the pane. With the assistant switched
off there is no Ask, and a Redis or ClickHouse connection has none.

## SQL on ClickHouse

Tabletist only reads [ClickHouse](/connections/#clickhouse), so the switch
stays on **Read-only**. ClickHouse's own read-only mode still lets a
statement read the server's files, so Tabletist checks each statement too. It
runs what it knows to be a read and refuses everything else.

The whole script is checked before any of it is sent. One statement that is
refused stops them all, with its place: "line 1, column 8: on ClickHouse,
Tabletist does not run a function that is not on its list; nothing was run".
The statements then run one by one, and not in one transaction: each sees the
data of its own moment. The first error ends the run, and the results before
it stay.

### Statements that run

| Statement | What of it |
| --- | --- |
| `SELECT` | With `WITH`, joins, `ARRAY JOIN`, `PREWHERE`, `FINAL`, `SAMPLE`, `GROUP BY` with `ROLLUP`, `CUBE` and `GROUPING SETS`, window functions, `QUALIFY`, `LIMIT BY`, `WITH FILL`, `UNION`, `EXCEPT` and `INTERSECT` |
| `EXPLAIN` | Of a `SELECT`: `AST`, `SYNTAX`, `QUERY TREE`, `PLAN`, `PIPELINE` and `ESTIMATE`, with options that are 0 or 1 |
| `SHOW` | `DATABASES`, `TABLES`, `DICTIONARIES`, `COLUMNS` and `CREATE` |
| `DESCRIBE`, `EXISTS` | Of a table by its name |

These do not run:

- Anything that writes or changes a setting: `INSERT`, `ALTER`, `SET`, `USE`,
  `KILL`, `SYSTEM`, and a `SETTINGS` clause at any depth.
- `FORMAT` and `INTO OUTFILE`. [Export the result](/browsing-data/#exporting-a-sql-result)
  instead.
- `WITH TOTALS`. `WITH ROLLUP` gives the totals as rows.
- `APPLY` after a `*`, `{name:Type}` parameters, and maps written in braces
  (write `map('a', 1)`).

A table or a column named like a word of ClickHouse's SQL, such as `format`
or `values`, goes in backticks.

### Functions that run

A statement calls functions from a list of more than 400 of ClickHouse's
own: for numbers, text, dates and times, arrays, maps, JSON, URLs, hashes,
conversions, aggregates and windows. Each works from its arguments alone, the clock or
chance.

- **Not on the list** is what reaches past the query's tables or waits:
  `file`, `dictGet`, `joinGet` and `sleep`, for example. A function can also
  be missing only because nobody added it yet:
  [ask for it](https://github.com/tabletist/tabletist/issues).
- **Table functions** are `numbers`, `numbers_mt`, `zeros`, `zeros_mt`,
  `generateSeries` and `generate_series`. `url`, `s3`, `remote` and the
  others are refused.
- **Combinators** are `If`, `Distinct`, `Array`, `OrNull`, `OrDefault`,
  `State` and `Merge`, each with `If` after it too: `sumIf`, `uniqOrNullIf`.
- **Spelling is ClickHouse's.** `SUM` runs, as ClickHouse reads `sum` in any
  case. `todate` is refused: only `toDate` is the function.
- **Functions a user made** on the server are refused, whatever their name.
  Tabletist asks the server which are its own before each run.
- **A function inside a function** is written out: `arrayMap(x -> upper(x),
  tags)`, not by its name alone.

What a view or a table's engine reads behind its name is not checked: see
[What stays with the server](/connections/#what-stays-with-the-server).

### Limits on ClickHouse

- A statement is at most 256 KiB, and a script 100 statements and 1 MiB.
- A result takes up to 64 MiB of memory, and a script's results 256 MiB
  together, whatever **Limit** and **Show all** ask for. A result past that
  is an error, and no part of it is shown.
- Cancel and the timeout stop the statement on the server. Nothing else goes
  to the server on that connection until the statement is known to have
  ended, and when that cannot be confirmed the next one fails and says so.
- An error is in Tabletist's words with ClickHouse's error code, as the
  server's own text can repeat values of your data.

## What is kept

You do not have to save a script. When Tabletist quits, its SQL editors
are kept with their text, their number, whether they were read-write and
their place among the tabs, and they come back when the window does.
Scripts are also written while you type, so a crash costs the last two
seconds at most. A connection you closed gives its editors back the next
time you open it.

Nothing runs when an editor comes back. Results are not kept, and neither
is a suggestion of Ask you had not accepted. On production an editor comes
back read-only, and on a connection that opens read-only its runs are.

A script over 1 MB is not kept. Tabletist says so once, when the script
gets that long.

Scripts are kept on this computer, in
[`scripts.json`](/files-and-command-line/), which only your
account can read. They can hold passwords and customers' data that you
typed. Deleting a connection deletes its scripts. **Settings › General ›
Restore tabs and filters**, turned off, keeps none and deletes those kept.

An agent's call opened with **Edit a copy** in a
[replay](/agents/#replay-a-call) is a script like any other from then on:
kept here, run on your own session, and sent when you use
[Ask](#ask). It starts without the call's values. The replay itself is not
an editor, and nothing of it is kept.

## Reopen a closed tab

:look[Cmd/Ctrl+Shift+T]{all}:look[:key[Mod+Shift+T]]{mac win linux}:look[:key[Ctrl+Shift+T], or :key[u] on the start screen,]{omarchy} brings back the last tab you
closed in the window, where it was: a SQL editor with its script and its
mode, or a table or view with its view, sort and filter. Press it again
for the one before.:look[ On macOS and Windows it is **File › Reopen Closed Tab** too, and in the classic looks `> Reopen closed tab` in quick open. In the Omarchy look `u` on the start screen does it as well.]{all}:look[ **File › Reopen Closed Tab** and `> Reopen closed tab` in quick open do the same.]{mac win}:look[ `> Reopen closed tab` in quick open does the same.]{linux}

Tabletist remembers the last 20 editors with a script and the last 20
tables and views of each window, until it quits. Close the connection and
they are there again when you open it. Edits you discarded to close a
table do not come back, and nothing runs but the table's own read.

## History

Each connection window has a **History** tab: every statement run on the
connection, the newest first and grouped by day. :look[Show it with Cmd/Ctrl+Y, **View › History** on macOS, the clock at the right of the sidebar's SQL Editor button, `> History` in quick open, or `:history` in the Omarchy look.]{all}:look[Show it with :key[Mod+Y], **View › History**, the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{mac}:look[Show it with :key[Mod+Y], the clock at the right of the sidebar's SQL Editor button, or `> History` in quick open.]{win linux}:look[Show it with `:history`.]{omarchy}
It never opens by itself, and closes like any tab.

It keeps every source, each marked as such:

- **SQL editor**: each statement as it was split and run, by its tab's
  name. A run of three statements is three entries.
- **Grid save**: a table's Save as one entry, the whole transaction, with
  the values you typed written in.
- **Filter**: the `SELECT` a table ran for a filter or a sort you set,
  with the filter and the sort.
- **Agent**: an agent's run, marked in the accent colour. What the agent
  sent stays in the [Agents Log](/agents/#the-log) alone:
  the entry keeps when it ran, the tool, its rows, how long it took and how
  it ended, and **Show in Agents Log** opens its call there, where a read
can be [replayed](/agents/#replay-a-call). A replay makes no entry here. The agent's
  name is read from the log while it holds the call. Once the log drops
  the call, the entry says it is no longer there.
- **Export**: the `SELECT` a [table's export](/browsing-data/#exporting)
  ran, with the rows it wrote and how it ended. Never the rows, nor the
  file's name.

Tabletist's own reads of the schema, the row estimates and completion's
are not kept, nor is a table read with no filter or sort of yours.

Select an entry to see it whole. A read (`SELECT`, `WITH` that writes
nothing, `EXPLAIN` without `ANALYZE`, `SHOW`, and a filter's query)
offers **Run again**, which opens a new SQL editor with it and runs it,
as a new tab runs: read-only by default, with the Editor's row limit and
timeout, on the connection's current database. On production, and on a
connection that opens read-only, that editor is read-only whatever the
settings. Errors and cancelled reads run again too. A write is never run
again from History: **Open in SQL editor** puts it in a new read-only
editor, which runs nothing until you switch it to read-write and run it.
**Reapply filter** opens a filter's table with its filter and sort, and
**Copy SQL** copies the statement.

The filters above the list choose a source and a result, and **Search
SQL…** finds a text in the statements, in any case; an agent's entry is
found by its agent and tool alone. :look[In the Omarchy look `/` opens the same filter as a line: plain words search the SQL, and `source:` and `result:` choose.]{omarchy all}

The history is kept on this computer, never with a result's rows: the
last 1,000 statements of each connection, which **Settings › Editor ›
Keep query history** changes, or turns off. **Clear history…** in the tab
deletes the connection's history once you say so, and the one in
**Settings › Editor** every connection's. A grid save's entry holds the
values you typed, so clear the history to delete them from this computer.
