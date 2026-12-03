# The website: a look switch

The third step of the documentation's reading work, after reading comfort
(#422) and the page split (#424). Each page addresses three looks, macOS,
Windows and Omarchy, in almost every paragraph about keys. A switch in the
header picks one, and the pages then show that look's keys, as keycaps,
and that look's text only.

The mockups are on the design canvas, page Website: "Website – Look
switch and keycaps", light and dark.

## What the survey found

- "in the Omarchy look" appears 92 times in `docs/src/content/docs/*.md`;
  "on Windows", "on macOS" or "on macOS and Windows" 91 more. Most are in
  Settings file (34), Settings window (33), Browsing data (27) and
  Connections (20).
- About 350 key combinations sit in sentences, none drawn as a keycap.
  Only key tables have caps (`src/markdown/keys.mjs`, `tables.mjs`).
- The site has no server: GitHub Pages under `/tabletist`. Anything per
  look happens in the browser and falls back to today's text.

## Out of scope

- Converting every page. This spec ships in five runs (below); the first
  converts one page.
- Keys in pictures or alt text.

## The design

### 1. The switch

A `LookSwitch.astro` component: a fieldset named "Look" holding three
radio buttons, macOS, Windows and Omarchy, drawn as one pill with the
chosen one filled (accent low, accent high text), a keyboard icon before
it, and the tooltip "Show the keys and text of one look". Arrows move the
choice, as in any radio group.

It overrides Starlight's `ThemeSelect` (the override renders the switch,
then Starlight's own theme select), so it stands in the header's right
group on a wide screen and in the menu's footer below 50rem, where
Starlight puts the theme select. Each copy's radio buttons have their own
`name`.

The look is `document.documentElement.dataset.look`: `mac`, `win` or
`omarchy`. An inline script in a `ThemeProvider` override sets it before
the page is drawn, as Starlight sets the theme: the look stored in
`localStorage` under `tabletist-look`, else a guess from
`navigator.userAgentData?.platform ?? navigator.platform`: Mac (and
iPhone, iPad) is `mac`, Win is `win`, Linux is `omarchy`, anything else
`mac`. A click stores the choice and changes the attribute; every page
reads it. Storage that throws is ignored: the guess stands for the visit.

Without JavaScript the attribute is never set, the switch is hidden by
CSS (`:root:not([data-look]) .look-switch`), and the page shows the
all-looks text.

### 2. Marking keys: `:key`

A text directive, which Astro's Markdown processor (Sätteri) already
parses:

```
:key[Mod+Alt+C]{omarchy="`gy`"}
:key[Ctrl+Cmd+1]{win="Alt+1"}
:key[Esc]
```

- The label is the key in every look. `Mod` is Cmd in the macOS look and
  Ctrl in the others.
- `mac`, `win` and `omarchy` give a look its own key instead.
- A value in backticks is read as a key table's code span is: a vim
  sequence (`` `gy` ``, one cap, as the Omarchy key tables draw it) or a
  `:` command, which stays code.
- A key with Mod that the Omarchy look can see (it is not inside a
  passage for macOS and Windows only) needs an `omarchy` value, or the
  build fails and names the page and the key. The Omarchy look's Mod is
  not Ctrl often enough to assume it.
- A `[` or `]` key is written `\[` or `\]` in the label.
- An empty label, or an attribute other than `mac`, `win` and `omarchy`,
  fails the build.
- No marker goes in a heading: its words would go into the heading's
  anchor and its "On this page" entry once for each look. A marker in a
  heading fails the build.

### 3. Marking text: `:look`

```
:look[In the Omarchy look `v` starts a selection.]{omarchy all}
:look[On macOS and Windows,]{all}
:look[Mod, Ctrl or Alt]{all}:look[:key[Cmd], :key[Ctrl] or :key[Alt]]{mac}

:::look{mac win all}
A paragraph, list or table for the macOS and Windows looks.
:::
```

A passage is shown only in the looks it names. `all` names the all-looks
reading (no JavaScript, the Markdown copies): a passage that names it is
part of that reading, and one that does not is a look's own wording,
shown only when that look is chosen. `{all}` alone carries the words that
only make sense when every look is written out, such as "On macOS and
Windows,". An unknown name, or none, fails the build. Keys inside a
passage are `:key` as anywhere else. A marker stays on one line (a label
broken over two lines loses its attributes), and a table needs a blank
line before a closing `:::`.

A table row whose first cell, or a list item whose one paragraph, is made
of passages alone (spaces aside) is itself a passage for what they name
together: the row or the item is shown in those looks, its keys are seen
by them alone, and the Markdown copies leave it out, line and all, when
it does not name `all`. So an option for one look, or an option each look
names its own way, is written

```
| :look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy} | ... |
| :look[**Row density** (Omarchy: row height)]{all}:look[**Row density**]{mac win}:look[**row height**]{omarchy} | ... |
```

and its anchor is named after the `all` words, as today
(`#theme-omarchy`, `#row-density-omarchy-row-height`).

### 4. The all-looks text

The no-JavaScript page, the `.md` copies and `llms-full.txt` are built
from the markers, in one style:

- Each look's key is worked out (Mod as Cmd or Ctrl), then written:
  - macOS and Windows alike but for Cmd and Ctrl: `Cmd/Ctrl+Alt+C`;
  - alike: `Esc`;
  - different: `Ctrl+Cmd+1 on macOS, Alt+1 on Windows`;
  - the Omarchy look's, where it differs and the look can see the key:
    ` (Ctrl+C in the Omarchy look)` after the rest. Where it is Windows'
    key, `Cmd/Ctrl` already says it and nothing is added, and two
    systems' keys end `on Windows and in the Omarchy look`;
  - a backticked value keeps its backticks.
- A `:look` passage that names `all` is its text, without the marker;
  one that does not is left out, with its blank lines.

So `**Cancel.** :key[Mod+.]{omarchy="Ctrl+C"} cancels a running query.`
reads "**Cancel.** Cmd/Ctrl+. (Ctrl+C in the Omarchy look) cancels a
running query." This is a rewording of today's text where a page wrote
the Omarchy key in a second sentence; the meaning stays.

The page's HTML carries this text in a span marked `data-looks="all"`,
and each distinct drawing of the key as caps in a span marked
`data-looks="mac"` (or `"win omarchy"` when two looks draw it alike).
CSS shows the `all` span while no look is chosen and the matching variant
once one is. The variants carry
`data-pagefind-ignore`, so search indexes the all-looks text once.

The `.md` copies use the same rules on the page source
(`src/markdown/written.mjs`, which reads the source with Sätteri and
replaces each marker by its text), so no marker reaches a copy. It checks
each key as the page build does, so a bad marker fails the build here
too.

### 5. Keycaps per look

- Windows and Omarchy: a cap per key, joined by `+`, as key tables draw
  them today.
- macOS: modifiers as symbols, side by side with no `+`, in the order
  macOS menus use: ⌃ ⌥ ⇧ ⌘. Alt and Option are ⌥. Enter is Return,
  Backspace is Delete and Delete is Forward Delete. Each symbol cap holds
  its name for screen readers ("Command") in visually hidden text.
- A vim sequence is one cap, as the Omarchy key tables draw it; a `:`
  command stays code.
- A combination never wraps inside itself.

### 6. Key tables follow the switch

The key tables' cells (`Keys`, `Press`) in a `:look` passage get the same
variants: Mod becomes ⌘ or Ctrl with no marker, and a literal Cmd or Ctrl
is drawn in the chosen look's style. A key table in no passage is drawn
as written, in every look: a page not yet marked writes its tables for
one look (Omarchy keys for Omarchy, macOS for macOS), and redrawing them
would give a Mac reader Return and Delete for keys pressed on Omarchy. A cell that names two systems ("Ctrl+Cmd+1, 2,
3 on macOS, Alt+1, 2, 3 on Windows") is written with `:key` and shows
one. With no look chosen, a key table reads as today. The rule of 2
holds here too: a Mod in a key table the Omarchy look can see fails the
build. Today only Keyboard shortcuts has such tables, and section 7 puts
them out of the Omarchy look's sight.

### 7. Keyboard shortcuts in the Omarchy look

The page's tables are the macOS and Windows looks' keys. Its sections go
in `::::look{mac win all}`; its last section, "The Omarchy look", goes in
`::::look{omarchy all}`, its text in a note saying the Omarchy look's keys
are in [Omarchy keys](/tabletist/omarchy-keys/). Sentences in the macOS
and Windows part that speak of the Omarchy look go in `{all}`. A small script in the switch
hides "On this page" entries whose heading is hidden, and shows them
again when the look changes. Both pages keep their URLs and headings, so
`moved.json` needs nothing.

"Changing a key" stays visible in every look, since other pages link to
its anchor. Its body is in `::::look{mac win all}`, and the Omarchy look
sees a note in its place pointing to Omarchy keys' Settings keyboard
section.

Run 4 (section 10) puts the Omarchy keys page's tables here in the
note's place.

### 8. Checks

- `node --test`: the key resolution per look (Mod, the Mac names and
  order, backticked values), the all-looks text for each rule in 4, the
  directives to HTML, and the build errors (Mod with no Omarchy value
  where the Omarchy look sees it, an unknown look, an empty label, a
  marker in a heading).
- `scripts/check.mjs`: no `:key[`, `:look[`, `:::look` or a `{mac`,
  `{win`, `{omarchy` or `{all` left in a built page, a `.md` copy,
  `llms.txt` or `llms-full.txt`; no page (but the 404 page) with an
  empty content area, which is what a marker error that Astro only logs
  leaves; and no `:::` line drawn as a table cell or a paragraph, which
  is what a closing `:::` with no blank line after a table leaves.
- Not a test: the look of the caps and the switch. They are checked by
  eye in headless Chromium for each run (switch, a reload keeping the
  choice, another page keeping it, the page without JavaScript), as the
  rule for design checks says.

### 9. AGENTS.md

The Website section says how to mark a key and a passage, that Mod needs
an Omarchy value where the Omarchy look can see it, and that the
all-looks text is built from the markers.

### 10. One page for the looks

With a switch in the header, the Looks group reads oddly: The Omarchy
look and Omarchy keys are about one look whatever look is chosen,
Tabletist on macOS too, and the Windows look has no page. Run 4 replaces
the group with one page that follows the switch.

**Your look** (`your-look.md`, `/tabletist/your-look/`), last in the Use
group; the Looks group goes from `sidebar.mjs`, and `llms.txt` follows.

- An opening every look sees: Settings › Appearance › Interface picks
  the classic look or the Omarchy look, on every system; the classic look
  is the system's own, macOS's on a Mac, Windows' on Windows, and on
  Linux macOS's with its keys written with Ctrl. The switch in the header
  picks which part of the page shows.
- `::::look{mac all}`: today's Tabletist on macOS without its key
  tables: install, the window, the Keychain, SSH agents, the files.
- `::::look{win all}`: a Windows part written the same way: install, the
  window and its menu bar, Credential Manager, the SSH agent (OpenSSH,
  then Pageant), the files under `%APPDATA%` and `%LOCALAPPDATA%`. It is
  gathered from what the site already says (Download, Connections, Files
  and command line, Agents) and checked against the app's code; nothing
  in it is new behaviour.
- `::::look{linux all}`: Linux's classic look (section 11): how
  Settings › Appearance › Interface picks it, its keys written with Ctrl,
  no menu bar, the Secret Service, the XDG folders, the AppImage. Written
  the same way as the Windows part and checked against the code.
- `::::look{omarchy all}`: today's The Omarchy look: themes, pinning a
  theme, your own colors, the Settings screen, the font and its size.

Each part's headings are unique across the page ("Files on macOS",
"Files on Windows"), so no anchor gets a number; "On this page" hides the
other looks' headings, as on Keyboard shortcuts. Without JavaScript and
in the `.md` copies the four parts follow one another.

**Keyboard shortcuts takes the Omarchy keys.** The Omarchy keys page's
opening and tables go into the "The Omarchy look" section, in
`::::look{omarchy all}`, in place of its note, keeping their groups; their
headings are made unique against the macOS and Windows sections'. "Changing
a key"'s note for the Omarchy look points to that section's Settings ›
Keyboard group. Tabletist on macOS's key tables go: Keyboard shortcuts in
the macOS look shows the same keys, drawn as the macOS look draws them.

**Old addresses.** `moved.json` sends `omarchy/`, `omarchy-keys/` and
`macos/`, and each of their anchors, to where that text now is; the
check already fails on an entry that goes nowhere. Links in other pages
(13, in 6 pages, Keyboard shortcuts among them) go to the new places.

AGENTS.md's Website section says `keyboard-shortcuts.md` holds every
look's keys (the Omarchy column in its Omarchy section) and that
`your-look.md` holds each look's own window, files and system, in place
of what it says of `macos.md` and `omarchy-keys.md`.

### 11. Linux's classic look

On Linux, Settings › Appearance › Interface offers the classic look too:
macOS's window, with the keys of the Windows look (the app's
`Layout::Windows` binds and writes both), and no menu bar, which the app
builds on macOS and Windows only. The switch gives it a look of its own.

**Four looks.** `mac`, `win`, `omarchy` and `linux`, named in the switch
macOS, Windows, Linux (Omarchy) and Linux (Classic). The stored values of
the three earlier looks stay valid. A Linux visitor who has not chosen
still gets `omarchy`, the app's own default there.

**The switch is a menu.** Four segments with these names crowd the
header, and narrow screens most. In place of section 1's radio group,
`LookSwitch.astro` is a `<select>` named "Look", drawn as Starlight's
theme menu beside it: the keyboard icon, the chosen look and a chevron,
with the same tooltip. The system's own list opens on a click, and arrows
move the choice. It stands where the radio group stood, in the header and
in the menu's footer, and is hidden without JavaScript as before. The
canvas's Website artboards show it, light and dark, with the readings of
Windows and Linux (Classic) side by side.

**Markers.** A passage can name `linux` beside `mac`, `win`, `omarchy`
and `all` (`:look[...]{mac win linux}`, `:::look{linux all}`, rows made of
passages). The CSS hides, in the `linux` look, what does not name it, as
for the others.

**Keys.** In the `linux` look a key reads as in the Windows look: Mod is
Ctrl, caps joined by `+`, Windows' key names (Enter, Backspace), and a
`:key`'s `win` value is its value too. A `:key` takes no `linux` value:
the app binds the same keys in both. A Mod in a key table the `linux`
look sees is Ctrl there, so it needs no Omarchy value on that account.

**The reading with every look written out does not change.** "Cmd/Ctrl"
already covers Linux's classic look, so the pages without JavaScript, the
`.md` copies and llms.txt read as before.

**The sweep.** Every passage the pages marked so far (Keyboard
shortcuts, Settings window, Settings file, Browsing data, Editing data,
SQL editor, Agents; about 97) is read again for the `linux` look:

- Keys, and what the classic look draws ("the control is beside the
  theme's tiles"), name `linux` too.
- What macOS or Windows does as a system (the menu bar, the Keychain, the
  Dock, Credential Manager, the taskbar, `%APPDATA%`) does not.
- Where Linux does something else (the Secret Service, a desktop
  notification, the XDG folders), the `linux` look gets a version of its
  own beside the others, as a one-look version keeps the facts the page
  gave for every look.
- Key tables in `{mac win}` passages become `{mac win linux}`.

`linux` is one of the looks the markers' code knows, so the build checks
each key for it as for the others, and `npm run check` runs as before.

## How it ships

Five runs, a pull request each, each from `main`:

1. The switch, the markers, the caps, the all-looks text, the checks,
   and Keyboard shortcuts converted.
2. Settings window and Settings file.
3. Every other page but the three of the Looks group, in three pull
   requests: 3a the Use pages (Browsing data, Editing data, Editing
   files, SQL editor, Agents); 3b Linux's classic look (section 11): the
   menu, the `linux` look and the sweep of the pages marked so far; 3c
   Connections and the rest, marked for four looks.
4. One page for the looks (section 10).

## Decisions

- Before a visitor chooses, the look is guessed from the system: a Mac
  gets macOS, Windows gets Windows, Linux gets Omarchy, anything else
  macOS. (Igor: "Guess from the OS".)
- In the macOS view, modifiers are drawn as symbols (⌘ ⌥ ⇧ ⌃) and keys
  get their Mac names (Return, Delete); each cap names its key for screen
  readers. (Igor: "Symbols, Mac names".)
- On Keyboard shortcuts, the Omarchy view hides the macOS and Windows
  tables and points to Omarchy keys; both pages stay. (Igor: "A pointer
  to Omarchy keys".)
- Every marked passage follows the switch, not only keys: defaults,
  names and sentences for one look. (Igor: "Yes, all marked text".)
- Keys are marked with their values, and the all-looks text is built
  from them: `:key[Mod+Alt+C]{omarchy="`gy`"}` reads "Cmd/Ctrl+Alt+C
  (`gy` in the Omarchy look)" without JavaScript and in the Markdown
  copies. (Igor: "A: values, text built".)
- Igor approved the design as drawn on the canvas and summarized: the
  switch in the header and the phone menu, `:key` and `:look` with `all`,
  key tables following the switch by themselves, the build failing on a
  Mod with no Omarchy key, and Keyboard shortcuts converted in run 1.
  ("Approve, write the spec".)
- While building run 1: a vim sequence is one cap, as the key tables
  already draw it, not a cap per letter as the first mockup did; the
  canvas was changed to match. A one-look wording beside an `{all}`
  wording needed passages that the all-looks reading leaves out, so a
  passage is part of that reading only when it names `all`, as this
  spec's first draft said.
- After the code review of run 1: a marker in a heading fails the build;
  "Changing a key" stays for every look, with a pointer for Omarchy, so
  its anchor works from other pages; the `.md` copies check keys as the
  page build does; and `npm run check` fails on an empty page and on a
  `:::` swallowed by a table. Key variants are grouped by how they are
  drawn, so two looks share a span only when their caps are the same.
- After the pull request's review: a key table follows the switch only
  inside a `:look` passage, so the pages runs 2 and 3 mark keep their
  tables as written until then.
- While building run 2: the Settings pages' option tables have rows for
  one look ("Theme (Omarchy)") and options each look names its own way
  ("Row density (Omarchy: row height)"), and Settings file has list items
  for one look. A row or a list item made of passages alone is a passage
  itself, so those show in their looks with their own names and keep their
  anchors. In the Omarchy look rows take the app's own lowercase names,
  including four the page did not give before ("timestamptz zone",
  "production opens read-only", "confirm close with edits", "calendar for
  dates"). `Cmd/Ctrl+, (Ctrl+, in the Omarchy look)` repeated itself, so a
  key whose Omarchy value is Windows' is written once.
- After run 2's pull request: with the switch in the header, the Looks
  group reads oddly (Igor: "if we have a switch between the OSs on the
  top, than 'The Omarchy look' page looks weird when macOS or Windows is
  selected"). One page that follows the switch replaces it (Igor: "Yes,
  one page"): "Your look", last in Use; the Omarchy keys go into Keyboard
  shortcuts; the Windows look gets a part of its own, gathered from the
  site and checked against the code; and it ships as run 4, after run 3.
  (Igor chose each of these as offered.)
- While building run 3a: run 3 is two pull requests, as each run of the
  two Settings pages was already long. A key table for the classic looks
  alone (Editing data's keys while a cell is edited, which the Omarchy
  look does with vim keys) is written twice: as today, for the reading
  with every look written out, and with Mod, for macOS and Windows, so
  that reading never says Mod on a page that does not explain it. Where
  a passage leaves a sentence for one look, it keeps the facts the page
  gave for every look and drops only the other looks' (Add row stays in
  the Omarchy look's header, as the page said). Editing files speaks of
  Windows the system alone, and is left as it is.
- After run 3a's pull request: the switch had no look for Linux's classic
  look, whose window is macOS's and whose keys are Windows' (CodeRabbit
  saw a Linux reader shown Cmd+, in the macOS look). Igor: "We should
  have the 'Linux (Omarchy)' and 'Linux (Classic)'". He chose each of
  these as offered: a fourth name, `linux`, swept into the passages
  marked so far, case by case; a menu in place of the radio group, as
  four names crowd the header; Linux still guessed as the Omarchy look;
  and its own run, 3b, before Connections and the rest. A `:key` takes no
  `linux` value, as the app binds the same keys as the Windows look's.
- While building run 3c: of the pages left, Connections, Getting started,
  Speed and security and Download have keys or sentences for one look,
  and are marked. Files and command line, Administrator policy and Build
  from source speak of the systems, Translating's keys are examples, and
  the connections file has nothing per look, so they stay as they are.
  What is Tabletist and the home page point to the Looks group in their
  paragraph on the looks, and are left to run 4, which replaces it.
  Download's `U` for Download and install now names its look, as on
  Settings window.
- While building run 4: the Windows and Linux classic parts were checked
  against the code. Windows never installs its own updates (the installer
  and the `.zip` both point to the release), its checkbox says Keyring
  while the keyring is Credential Manager, and its grid is drawn in
  Inter. On Linux the classic look does not follow the desktop's light or
  dark: the app reads no system theme there, and System draws dark, so
  the page says only that Settings › Appearance chooses. The three old
  pages stay as short pages that say where their text went, as Settings
  and files does, and `moved.json` sends each of their anchors on. In
  Keyboard shortcuts the Omarchy look's Editing group is "Editing in the
  Omarchy look", as the classic looks have an Editing section; its other
  groups keep their names and anchors. The macOS part keeps the keys
  macOS keeps for itself, which its key tables said. After the pull
  request's review: the Omarchy look runs on Linux too, so installing,
  the Secret Service, SSH agents and the files are in a part both Linux
  looks see ("Tabletist on Linux"), after the Omarchy part.
