# The website's structure: design

Builds on #419 (the Starlight site) and #422 (reading comfort). Branch
`claude/docs-structure`, cut from #422's branch; its pull request follows
#422.

## Where it starts

- `settings-and-files.md` is 10,200 words under six headings: the
  Settings window (3,800), the settings file (2,600), Files (1,000), the
  connections file (1,800), the administrator's policy (900) and
  command-line options (120).
- `omarchy.md` is 6,000 words; its keyboard section is 5,400 of them.
- `editing-data.md` is 6,000 words; Edit files is 1,300 of them.
- The sidebar has two groups, Guide (10 pages) and Reference (5).
- The site is on GitHub Pages, so there are no server redirects, and a
  browser never sends a URL's `#heading` to the server.
- 43 links inside the site point into these three pages, 22 of them at a
  heading. Outside the site, the app links only to `translating/`, and the
  README to the home page, `download/`, `translating/` and
  `browsing-data.md`; none of those move.
- `crates/tabletist-core/src/connections/file.rs` has a test,
  `the_websites_example_is_read_and_written_as_it_shows`, that reads the
  connections file example out of `settings-and-files.md`, after the
  heading `## The connections file`.

## Pages and URLs

Pages stay flat in `docs/src/content/docs/`, so each URL is its file name.

| Today | Becomes | File |
| --- | --- | --- |
| Settings and files | The Settings window | `settings-window.md` |
| | The settings file | `settings-file.md` |
| | The connections file | `connections-file.md` |
| | Files and command line | `files-and-command-line.md` |
| | The administrator's policy | `administrator-policy.md` |
| | An index of the five | `settings-and-files.md` (kept) |
| The Omarchy look | The look, themes, colors and font | `omarchy.md` (kept) |
| | Omarchy keys | `omarchy-keys.md` |
| Editing data | Everything but files | `editing-data.md` (kept) |
| | Editing files | `editing-files.md` |

- **Files and command line** is the Files section (where Tabletist keeps
  its files) followed by Command-line options as a `##` heading.
- **Omarchy keys** is the section The keyboard of `omarchy.md`.
  `omarchy.md` keeps its opening, Themes and Settings.
- **Editing files** is the section Edit files with Edit a .duckdb file.
  `editing-data.md` keeps a one-line pointer to it where the section was.
- When a section becomes a page, its `##` heading becomes the page's
  title and the headings under it move up one level. Heading text does not
  change, so each heading keeps its anchor on its new page (`#the-keys`,
  `#edit-a-duckdb-file`), and so does each option row (`#rows-per-page`).
- Every new page has a `title` and a `description`, and opens with a
  paragraph on what it covers, as #422's rule asks. The text otherwise
  moves as it is; only links, heading levels and the openings change.
- **The index page**, `settings-and-files.md`, keeps its title and URL,
  opens with a sentence, and lists the five pages, each with its
  description. It is not in the sidebar, so `llms.txt` and `llms-full.txt`
  leave it out, and its front matter has `pagefind: false`, so search does
  not show it beside the pages it lists.

## The sidebar

`docs/src/sidebar.mjs` gets five groups:

| Group | Pages |
| --- | --- |
| Start | What is Tabletist, Download, Getting started |
| Use | Browsing data, Editing data, Editing files, SQL editor, Agents |
| Looks | The Omarchy look, Omarchy keys, Tabletist on macOS |
| Reference | Connections, Keyboard shortcuts, The Settings window, The settings file, The connections file, Files and command line, The administrator's policy |
| Project | Speed and security, Build from source, Translating |

`llms.txt` and `llms-full.txt` follow the sidebar's order already.

## Old links

- **A frozen map, `docs/src/moved.json`.** While the three old pages are
  still whole, a one-off script reads every `id` in their built HTML
  (headings and option rows) and, after the split, notes for each id that
  left its page the new page that holds it:
  `{ "settings-and-files": { "rows-per-page": "settings-window", ... }, "omarchy": { ... }, "editing-data": { ... } }`.
  The ids people link to are the old pages' ids, which never change, so
  the map is written once and only shrinks if a page is removed. An id
  that became a page's title (`the-connections-file`) maps to its page
  with no heading. `omarchy.md` has two Settings headings today
  (`#settings`, the keys of Settings, and `#settings-1`, the look's).
  After the split `#settings` names the look's Settings on `omarchy/`, and
  neither id is mapped: `#settings` lands on the look's Settings and
  `#settings-1` at the top of `omarchy/`, which links to Omarchy keys.
- **The redirect.** The three old pages carry a small inline script, put
  on them by a component that reads `moved.json` for the page it is on.
  When the URL's hash names an id that the page does not have and the map
  does, it replaces the URL with the new page and the same hash
  (`location.replace`), on load and on `hashchange`. A hash the page still
  has, or none, leaves the page alone.
- **Without JavaScript**, the index page lists the five pages, and a moved
  heading of `omarchy/` or `editing-data/` opens that page at the top,
  which links to the new page.

## Links inside the site

All 43 links into the three pages point at the new pages directly
(`/tabletist/settings-window/#rows-per-page`), never through the map. The
links validator fails the build on a link left at a heading that moved.
Links between sections that are now on different pages become links
between pages (`[The administrator's policy](/tabletist/administrator-policy/)`).

## Code and text outside the pages

- The test in `connections/file.rs` reads `connections-file.md` and takes
  its first ` ```toml ` block, as the heading it split on is now the
  page's title. It keeps its CRLF handling.
- AGENTS.md's Website section names the new files: `omarchy-keys.md`
  writes the Omarchy column; the settings pages follow `settings.rs` and
  `paths.rs`; the test reads `connections-file.md`'s example. It also says
  a page split moves its ids into `moved.json`.

## Checks

- `docs/scripts/check.mjs` fails if an id in `moved.json` is missing from
  its target page's built HTML, or is still on the old page (a map entry
  that would never fire). A heading renamed later then breaks the build,
  not an old link.
- `npm run check` and the links validator pass;
  `cargo test -p tabletist-core the_websites_example` passes.
- By hand, in headless Chromium: `settings-and-files/#the-connections-file`,
  `settings-and-files/#rows-per-page`, `omarchy/#the-structure-view` and
  `editing-data/#edit-a-duckdb-file` each land on their new page at that
  heading; `settings-and-files/` and `omarchy/#themes` stay put.
- The sidebar, the index page and two new pages, looked at in light and
  dark at 1440 and 390 wide.

## Left out

- **The look switch.** Keys for each look stay as they are written today;
  splitting Omarchy keys out does not change them.
- **Splitting macOS.** At 2,900 words, Tabletist on macOS stays one page.
- **Rewriting text.** Beyond openings, links and heading levels, the text
  moves unchanged.

## Decisions

- **Settings and files: five pages.** Settings window; The settings file;
  The connections file; Files and command line (where files live, and the
  options); The administrator's policy. Each part is long enough for a
  page, and the 120-word options list sits with the files it names.
- **Omarchy: the keys move to their own page.** "The Omarchy look" keeps
  the look, themes, colors and font; "Omarchy keys" holds the keys.
  macOS stays one page. The page is mostly a key reference, and the look
  itself was hard to find under it.
- **Editing data: two pages.** "Editing files" (CSV and .duckdb) moves
  out; dates, types and foreign keys stay under Change a value. Editing
  files is a task of its own; the types belong to changing a value.
- **Sidebar: five groups**, Start, Use, Looks, Reference and Project, as
  above. A reader finds the first steps, the daily tasks and the reference
  apart.
- **Old links: an index page and an anchor map.** `editing-data/` and
  `omarchy/` keep their URLs, as most of their text stays;
  `settings-and-files/` becomes an index of the five pages, out of the
  sidebar; a script on the three old pages sends a moved heading to its
  new page, and the site check fails if a target is missing. Deep links
  from outside keep working on static hosting.
- **The design as presented** ("Looks right"): pages and URLs, the frozen
  map, inside links pointing at the new pages, and the checks.
