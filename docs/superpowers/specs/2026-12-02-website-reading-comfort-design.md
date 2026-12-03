# The website: reading comfort

The first of three steps that improve how the documentation reads on the
Starlight site (pull request #419). The other two, a look switch for keys
and splitting the longest pages, get their own designs later. This one
changes how the pages are drawn and adds a little text; it rewrites no
page's content.

## What the survey found

- Settings and Files is 10,000 words in 6 sections. Its option tables put
  a paragraph in the middle of three columns; at phone width that column
  is about one word per line.
- Keys are plain text in 47 key tables (about 460 rows) and in the prose.
- Only the home page's main screenshot has a dark copy, so dark mode shows
  light pictures.
- Six pages open on a heading with no sentence before it.
- Page titles mix sentence case ("Speed and security") and title case
  ("Browsing Data").
- The home page's nine cards sit in two columns, so the last is alone.

## Out of scope

- Keys inside sentences ("press Cmd/Ctrl+I"). The look switch (step 2)
  marks every key in the prose; marking them now would be done twice.
- Splitting pages and regrouping the sidebar (step 3).
- Captions under screenshots. Each picture's alt text already says what it
  shows, and a caption repeating it would be read twice by a screen reader.

## The design

### 1. Option tables as a stacked list

A rehype plugin, `docs/src/plugins/rehype-tables.mjs`, reads each table's
header row. A table whose header is a name, a text and a default is an
option table:

| First column | Second | Third |
| --- | --- | --- |
| Option, Key or Menu | Choices or Values | Default or Without it |

Today that is 10 tables with about 120 rows: 9 in Settings and Files
and 1 in SQL Editor. The plugin adds the class `options` to the table,
`data-label="<third header>"` to each third cell, and an `id` to each row:
the slug of the first cell's text, as Starlight slugs headings
(github-slugger), so "Rows per page" is `#rows-per-page`.

`tabletist.css` draws `table.options` as a list: each row is a block with
the name on the left and the default on the right of one line, written as
`Default: System` (the label from `data-label`), and the second cell full
width below. The header row is hidden visually and kept for screen
readers. Wide and narrow screens get the same list.

Browsing Data's "Rows per page" link points at `#rows-per-page` instead of
`#the-settings-window`. Other links into Settings and Files stay as they
are.

### 2. Keys as keycaps in key tables

The same plugin finds key columns by their header: `Keys` (43 tables),
`Press` (3) and the `Keys` column of `Question | Keys` (1). In those
cells it splits the text into keys and words:

- A key is a modifier (`Cmd`, `Ctrl`, `Alt`, `Shift`, `Mod`, `Option`,
  `Cmd/Ctrl`), a named key (`Enter`, `Esc`, `Tab`, `Space`, `Backspace`,
  `Delete`, `Home`, `End`, `Up`, `Down`, `Left`, `Right`, `F1` to `F12`,
  `PageUp`, `PageDown`) or a single character.
- A combination is keys joined by `+`, and becomes one caps per key with
  the `+` between them: `Ctrl+Shift+C` is three caps.
- Inline code in a key cell (`` `Ctrl+P` ``, `` `j` ``) is read the same
  way and its code mark dropped.
- Anything else (`to`, `arrows`, `with nothing typed`) stays plain text.

Each cap is a `<kbd>`, drawn in `tabletist.css` with a hairline border, a
thicker bottom edge and the monospace font, in light and dark.

The Markdown copies, `llms.txt` and `llms-full.txt` are built from the
page source and do not change.

### 3. Dark screenshots and a larger view

The 12 macOS pictures the pages use that have no dark copy get one,
rendered from the same Bookshop scenes in `src/shots.rs` with the dark
theme, as `macos-table-dark.webp` was: `connection-edit`, `connections`,
`edit-conflict`, `edit-pending`, `edit-production`, `edit-review`,
`filter`, `settings`, `sql`, `sql-committed`, `sql-complete`,
`structure`. Each is `assets/screenshots/macos-<name>-dark.webp`, the same
size as its light one. Igor sees them before they are pushed. The
Omarchy pictures are dark already and stay one each.

A rehype plugin, `docs/src/plugins/rehype-shots.mjs`, finds each
`<a class="shot">` whose picture has a `-dark.webp` beside it in
`assets/screenshots/`, and writes a second link with the dark copy after
it. The light one gets `dark:sl-hidden` and the dark one
`light:sl-hidden`, Starlight's own classes, as the home page's hero does.
The page source keeps one link per picture.

Clicking a screenshot opens it large over the page in a `<dialog>`: the
picture at up to the window's size, its alt text as the dialog's label.
Esc, a click anywhere or its close button closes it, and the keyboard
goes back to the link. A click with a modifier key, and any click without
JavaScript, opens the file as today. The script and the dialog live in
`docs/src/components/ShotZoom.astro`, which the footer override puts on
every page.

### 4. Caution and note boxes

Passages that warn become Starlight asides in the page source:
`:::caution` for what can lose work or write where it should not
(production, read-only, edits discarded without asking), `:::note` for
what a reader needs before a task (a writable connection, a server
feature). The plan lists each passage with its page and line, so any can
be dropped in review. The wording inside a box stays as it is. In the
`.md` copies and `llms-full.txt` an aside shows as its `:::` block.

### 5. Page openings and titles

The six pages that open on a heading get one short paragraph first,
saying what the page covers: Browsing data, Build from source,
Connections, Getting started, Settings and files, What is Tabletist?.

Eight titles change to sentence case: Browsing data, Build from source,
Editing data, Getting started, Keyboard shortcuts, SQL editor, Settings
and files, The Omarchy look. Link text elsewhere that quotes one of these
titles changes with it. URLs, file names and heading anchors stay.

### 6. The home page

- Less space above the hero's headline: about half of today's.
- The cards are three across from 72rem, two from 50rem, one below.
- Each card's text is cut to two or three lines on a wide screen, and
  keeps its link.

### 7. Checks and AGENTS.md

`docs/scripts/check.mjs` also fails on two elements with the same `id` in
one page (the option rows' ids sit beside the headings'). The check that
every `/tabletist/` picture exists in the site already covers the dark
copies.

AGENTS.md's Website section says: titles are in sentence case; a dark
copy of a screenshot is `<name>-dark.webp` and shows in dark mode by
itself; key tables draw their keys as caps by their header (`Keys`,
`Press`); asides are for warnings and prerequisites.

## How it ships

Its own pull request from `claude/docs-reading-comfort`, which starts from
#419's branch and is rebased on `main` once #419 merges. The pictures are
pushed only after Igor has seen them.

## Decisions

- Settings options read as a stacked list: the option's name and its
  default on one line, the explanation full width below. Styling only;
  the page text stays as it is. (Fixes the phone view without rewriting
  about 60 options or flooding "On this page".)
- Every page title and sidebar entry uses sentence case. (Matches the
  headings inside the pages.)
- The guide's macOS screenshots get dark copies, shown in dark mode.
  (Dark mode showed light pictures.) The new pictures are shown to Igor
  before they are pushed.
- The home page keeps its nine cards, three across on wide screens, with
  shorter text. (Removes the lone last card.)
- Igor approved the design as presented: option tables and key tables
  marked by a build step from their headers, dark copies plus a larger
  view on click, caution and note boxes, openings for six pages and
  sentence-case titles, the home page's spacing and cards, as its own
  pull request after #419. ("Looks right".)
