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

- Converting every page. This spec ships in three runs (below); the first
  converts one page.
- Changing what the Omarchy keys and Tabletist on macOS pages list. They
  describe one look each and are read as they are.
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
  sequence (`` `gy` ``, a cap per letter) or a `:` command, which stays
  code.
- A key with Mod that the Omarchy look can see (it is not inside a
  passage for macOS and Windows only) needs an `omarchy` value, or the
  build fails and names the page and the key. The Omarchy look's Mod is
  not Ctrl often enough to assume it.
- A `[` or `]` key is written `\[` or `\]` in the label.

### 3. Marking text: `:look`

```
:look[In the Omarchy look `v` starts a selection.]{omarchy}
:look[On macOS and Windows,]{all}

:::look{mac win}
A paragraph, list or table for the macOS and Windows looks.
:::
```

A passage is shown only in the looks it names. `all` names the all-looks
reading (no JavaScript, the Markdown copies): it carries the words that
only make sense when every look is written out, such as "On macOS and
Windows,". An unknown name fails the build. Keys inside a passage are
`:key` as anywhere else.

### 4. The all-looks text

The no-JavaScript page, the `.md` copies and `llms-full.txt` are built
from the markers, in one style:

- Each look's key is worked out (Mod as Cmd or Ctrl), then written:
  - macOS and Windows alike but for Cmd and Ctrl: `Cmd/Ctrl+Alt+C`;
  - alike: `Esc`;
  - different: `Ctrl+Cmd+1 on macOS, Alt+1 on Windows`;
  - the Omarchy look's, where it differs and the look can see the key:
    ` (Ctrl+C in the Omarchy look)` after the rest;
  - a backticked value keeps its backticks.
- A `:look` passage is its text, without the marker; one that does not
  name `all` and names every look is the same. A `:look[…]{all}` passage
  shows here only.

So `**Cancel.** :key[Mod+.]{omarchy="Ctrl+C"} cancels a running query.`
reads "**Cancel.** Cmd/Ctrl+. (Ctrl+C in the Omarchy look) cancels a
running query." This is a rewording of today's text where a page wrote
the Omarchy key in a second sentence; the meaning stays.

The page's HTML carries this text in a `<span class="look-all">`, and
each distinct key as caps in a span marked `data-looks="mac"` (or
`"win omarchy"` when two looks share it). CSS shows `.look-all` while no
look is chosen and the matching variant once one is. The variants carry
`data-pagefind-ignore`, so search indexes the all-looks text once.

The `.md` copies use the same function on the page source
(`src/markdown/looks.mjs`, which reads the source with Sätteri and
replaces each marker by its text), so no marker reaches a copy.

### 5. Keycaps per look

- Windows and Omarchy: a cap per key, joined by `+`, as key tables draw
  them today.
- macOS: modifiers as symbols, side by side with no `+`, in the order
  macOS menus use: ⌃ ⌥ ⇧ ⌘. Alt and Option are ⌥. Enter is Return,
  Backspace is Delete and Delete is Forward Delete. Each symbol cap holds
  its name for screen readers ("Command") in visually hidden text.
- A vim sequence is a cap per letter with a space between; a `:` command
  stays code.
- A combination never wraps inside itself.

### 6. Key tables follow the switch

The key tables' cells (`Keys`, `Press`) get the same variants: Mod
becomes ⌘ or Ctrl with no marker, and a literal Cmd or Ctrl is drawn in
the chosen look's style. A cell that names two systems ("Ctrl+Cmd+1, 2,
3 on macOS, Alt+1, 2, 3 on Windows") is written with `:key` and shows
one. With no look chosen, a key table reads as today. The rule of 2
holds here too: a Mod in a key table the Omarchy look can see fails the
build. Today only Keyboard shortcuts has such tables, and section 7 puts
them out of the Omarchy look's sight.

### 7. Keyboard shortcuts in the Omarchy look

The page's tables are the macOS and Windows looks' keys. Its sections go
in `:::look{mac win all}`; its last section, "The Omarchy look", becomes
a note in `:::look{omarchy all}` saying the Omarchy look's keys are in
[Omarchy keys](/tabletist/omarchy-keys/). A small script in the switch
hides "On this page" entries whose heading is hidden, and shows them
again when the look changes. Both pages keep their URLs and headings, so
`moved.json` needs nothing.

### 8. Checks

- `node --test`: the key resolution per look (Mod, the Mac names and
  order, backticked values), the all-looks text for each rule in 4, the
  directives to HTML, and the build errors (Mod with no Omarchy value
  where the Omarchy look sees it, an unknown look).
- `scripts/check.mjs`: no `:key[` or `:look[` or `:::look` left in a built
  page, a `.md` copy, `llms.txt` or `llms-full.txt`.
- Not a test: the look of the caps and the switch. They are checked by
  eye in headless Chromium for each run (switch, a reload keeping the
  choice, another page keeping it, the page without JavaScript), as the
  rule for design checks says.

### 9. AGENTS.md

The Website section says how to mark a key and a passage, that Mod needs
an Omarchy value where the Omarchy look can see it, and that the
all-looks text is built from the markers.

## How it ships

Three runs, a pull request each, each from `main`:

1. The switch, the markers, the caps, the all-looks text, the checks,
   and Keyboard shortcuts converted.
2. Settings window and Settings file.
3. Every other page.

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
