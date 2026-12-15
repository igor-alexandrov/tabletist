# The time inside UUIDv7 and ULID values

A UUIDv7 and a ULID begin with the millisecond they were made at. Tabletist
says it: "Created 13 Dec 2026, 09:30 · 3 days ago".

## Where it is said

- **The grid**, a table's and a SQL result's: as a tooltip of the cell under
  the pointer.
- **The row panel**: as a line under the value, in every look. This is the
  way to it without a pointer, and the Omarchy look's. A screen reader hears
  it with the field.

The status line does not say it: it would repeat the panel, and take the
room of what is selected and the time a query took.

The value stays as it is wherever it is shown, copied, edited and exported.

## What is recognised

Only a whole value, decided from the value alone and never from a column's
name.

| | Form | Made between |
|---|---|---|
| UUIDv7 | 36 characters with hyphens, or 16 bytes (shown as a UUID); version 7, RFC variant | 1990-01-01 and a day from now |
| ULID | 26 characters of Crockford's base32, in one case, the first of them 0 to 7 | 2016-01-01 and a day from now |

- A UUIDv7 says what it is, but 16 bytes can be a hash, and a hash can be
  kept in a UUID column: one in 64 has the version and the variant. The
  range leaves about one of those in 20,000. It begins early, since a
  table moved to UUIDv7 often gives its old rows ids of their own dates.
- A ULID says nothing of what it is. Its range begins with the year it was
  published. That also leaves out every number of 26 digits: one that
  begins 00 or 01 reads as before October 2015, and 02 as after 2039. An
  id made later for an older date is not recognised.
- The day ahead is for a server whose clock runs fast.
- 32 hex digits without hyphens are not read: they are as likely an MD5.
- UUIDv1 and v6 are left out. New tables do not use them, and v1's time is
  seldom the question where they are met.

## How it reads

The day and the time to the minute, in the zone of the "Time zone for
timestamptz" setting. It is so on every engine, also on those whose own
timestamps are shown as stored: an id holds a moment, and no column says its
zone. Until a named zone is read, the system's stands in, as for a typed
date.

How long ago: "just now", minutes, hours within the day, "yesterday", days
up to 30, then whole months, then whole years.

## Beside what a cell already says

A cell with words of its own (what a pending cell was, why one failed, why
it cannot be edited) keeps them alone. The row panel has room for both. A
pending cell's line in the panel, and a new row's cell, go by the new value.

## Cost

The grid asks for the words of the one cell under the pointer, and draws no
cell differently. The panel asks for each field it draws. A value of another
length is turned away before any of it is read.
