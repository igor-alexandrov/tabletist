# Totals of the selected cells

Adding up a few cells means copying them into a spreadsheet. With this the
footer says the sum, the average, the smallest and the largest of the
numbers selected, beside the size of the selection:

    3 rows × 1 column selected   Sum 1,240.50   Avg 413.50   Min 12.00   Max 990.00

It is there in a table's grid and in a SQL result's. The SQL editor's
footer said nothing of a selection in the desktop looks, so it gets the
size too.

## What counts

- Cells of numeric columns (`ValueKind::Numeric`) that hold a number. A
  NULL is skipped, as SQL's own aggregates skip it.
- Not a key. A column of the table's primary key or of a foreign key holds
  numbers that name rows, and a sum of those is noise. The grid already
  leaves the same columns ungrouped, and both ask one function
  (`totals::is_key`). Nothing is shown until the table's structure is
  known, so a sum of ids never flashes up, nor stays where a describe
  failed. A SQL result does not
  say which of its columns are keys, so there every numeric column counts.
- Not text, even text that reads as a number, nor booleans, dates and
  times. A later version can give dates a smallest and a largest.
- `NaN` and the infinities are no numbers to add: one of them would leave
  nothing of the other cells. They are skipped, as is what a numeric
  column holds that is not a number: PostgreSQL's `money` (`$1.00`), text
  in a SQLite column.
- Whatever was skipped is said: `3 of 6 cells` follows the sum when not
  every selected cell counted.
- Several numeric columns are calculated together, as a spreadsheet does.
- Fewer than two numbers show nothing: the sum of one cell is the cell.
- One whole row shows nothing either: it is a record, and its price and its
  stock make no sum. Cells selected along one row are added.
- The rows loaded, as a selection covers no others.

Pending changes count as they read, as Copy takes them: a new value in
place of the loaded one, a new row's values, nothing for a DEFAULT or a
text that is no number. A row marked for deletion still counts, as it is
still copied.

## Exactness

Each number is taken as its decimal digits: an integer, a decimal's text,
or a float's shortest text, which is what the grid shows. They are added
as whole numbers of any size (`num-bigint`) with a decimal scale, never
through `f64`.

`num-bigint` is in the tree through the MySQL driver and DuckDB, so
nothing new is built. `rust_decimal` and `bigdecimal` are not in it; the
first holds 28 digits where PostgreSQL's `numeric` holds thousands.

- The sum has the largest scale among the numbers, as SQL's has:
  `1.50 + 2.5` is `4.00`.
- The average is rounded, half away from zero, to two decimals more than
  that scale, with the zeros past the scale dropped: `12.50`, `13.3333`.
- The smallest and the largest are written as their cells are.
- Where every number is a float, the sum and the average are written as
  the grid writes floats. Floats are approximate, and adding their shown
  digits gives `0.3` for `0.1 + 0.2`. Beside an exact number the digits
  stay exact, up to 40 of them.
- A number of more than 1,000 digits, or with such an exponent, does not
  count, so one cell cannot hold up the window.

## When it is calculated

`App::total_selections` runs where the row panel's text is made, before
each frame is drawn. It compares what the totals were made of (the page's
request, the structure's, the cursor, the range, the new rows and the
pending values) with what is there, and calculates only where they differ.
Only the tab in front is looked at.

## Where each look writes it

Numbers are grouped as the grid groups them (Settings › Group digits) and
in the language's marks.

**Desktop looks.** Each number is a piece of its own after the size. A click
copies it as the database would take it, without grouping, and a toast
says so.

**Omarchy.** The status line of a visual selection has them after its size,
in lower case, with no click: `sum 1240.50 · avg 413.50 · min 12.00 · max
990.00`. A selection dragged with the mouse is not written there, as its
size is not.

Where the room runs out they go from the end: the largest, the smallest,
the average, then the sum. The count of cells stands and goes with the
sum, which would mislead without it.

The size of the selection, which the footer said before, stands before them
all: ids with no foreign key declared make a long sum, and it must not push
the size out. Two things do give way to the totals, since a window 1280
wide with the row panel open has no room for both: the query's time in a
table's footer (not what a save wrote), and what became of the transaction
and the server in the SQL editor's. A selection without numbers changes
nothing there, and its size takes the room left.

In Omarchy the key hints give way to the sum alone; the average, the
smallest and the largest take what the keys leave. The totals give way to
the pending counts and to what the line has to say.
