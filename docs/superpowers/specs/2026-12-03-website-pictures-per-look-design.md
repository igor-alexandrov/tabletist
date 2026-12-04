# The website: pictures that follow the look switch

The look switch (#425 to #430) shows each page's keys and words for the
chosen look: macOS, Windows, Linux (Classic) or Linux (Omarchy). The
pictures do not follow it. Every picture in the running text is the macOS
one, so an Omarchy reader reads Omarchy keys beside a Mac window, and a
Windows reader never sees the Windows look. The 7 Omarchy pictures that
exist were last rendered on 2026-10-10 and 2026-10-19, before the app
changes the macOS set was rendered again for (2026-12-02), and their
recipe lives only in an old transcript.

## What the survey found

- 34 places in 10 pages show a picture (`<a class="shot" ...>`), plus the
  home page's hero. 20 name a macOS picture outside any look passage; the
  rest sit in a look's own part (Your look's four parts, Keyboard
  shortcuts' Omarchy section), show the Omarchy look on purpose (the home
  page), or show the Omarchy Settings screen to every look (Settings
  window).
- `docs/src/markdown/shots.mjs` already gives a picture its dark copy:
  where `assets/screenshots/<name>-dark.webp` exists, it writes a second
  link and marks the two `dark:sl-hidden` and `light:sl-hidden`.
- The switch hides an element whose `data-looks` lacks the chosen look
  (`tabletist.css`); with no look chosen (no JavaScript) only
  `data-looks~='all'` shows.
- Every picture has `loading="lazy"`, so a copy hidden with
  `display: none` is not downloaded.
- The screenshot tests already draw every look headless:
  `Look::ALL` is `standard()` (Windows: Inter, Windows keys),
  `macos()` and `omarchy()`, and Linux (Classic) is
  `Look::macos().with_keys(Layout::Windows)` (`Look::chosen`). The
  website's scenes (`workspace`, `edit_pending`, `sql_editor`, `pickers`
  and the rest in `src/shots.rs`) take a harness of any look.
- The pictures are the window's content only. Neither the macOS title bar
  and menu bar nor Windows' title bar and menu bar (muda, native) are in
  them; the Windows and Linux pictures are the same.

## The design

### 1. Four sets of pictures

Each picture the text shows exists once per look, named
`<look>-<scene>[-dark].webp` in `assets/screenshots/`, with `<look>` one
of `macos`, `windows`, `linux`, `omarchy`:

| Scene | Size | Classic looks | Omarchy |
|---|---|---|---|
| `table`, `structure`, `filter`, `edit-pending`, `edit-review`, `edit-conflict`, `edit-production`, `sql`, `sql-complete`, `sql-committed`, `connections` | 1280x800 | light and dark | Tokyo Night |
| `settings` | 1280x800 classic, 1440x900 Omarchy | the Settings window as the look shows it, light and dark | the Settings screen |
| `connection-edit` | 1440x900 classic, 1100x1016 Omarchy | the connection dialog, light and dark | the connection form |
| `workspace` (Omarchy only) | 1440x900 | | the wide workspace the home page and Your look show today as `omarchy-table` |

The Omarchy look follows its theme, so it has one picture per scene, in
Tokyo Night, as today. The classic looks follow the system's light or
dark, so they have both, as the macOS pictures do today.

A scene is staged the same way in every look, through the app's actions
where a key differs between looks (the filter bar opens with the look's
own key or its action, not with Cmd+F), so the four pictures show the
same moment.

### 2. A committed generator

The pictures are made by a test that is committed and run by hand:

- `src/shots/mock/website.rs`, a child of `mod mock` in `src/shots.rs`,
  holds `#[test] #[ignore] fn website()`. It
  asserts nothing: it renders every scene of section 1 in every look into
  `target/shots/website/`, with the same harness settings as today
  (`Harness::for_shots(size, 2.0, light, look)`, `pin_now(Some(NOW))`,
  `finish_animations`). It is not a design check and runs in no CI job.
- `docs/scripts/pictures.sh` runs it and converts each PNG with
  `magick ... -strip -define webp:lossless=true -define webp:method=6`
  into `assets/screenshots/`, then lists what changed.
- AGENTS.md's Website section says how to run it and that the pictures go
  to GitHub only after Igor has looked at them.

The old throwaway recipe and its memory note are retired.

### 3. Pictures follow the switch

`shots.mjs` gives a picture its look copies the way it gives it a dark
copy. For a link to `macos-<scene>.webp` that is not inside a look
passage, it writes one link per look that has `<look>-<scene>.webp`,
each in a `<span data-looks="...">` (`windows`, `linux`, `omarchy`); the
macOS link gets `mac all` and every look that has no copy of its own, so
that look sees the macOS picture, and a reader without JavaScript sees
the macOS picture, as today. Each copy keeps its dark copy, so a classic
look's picture still follows the site's light or dark.

The copies take the page's alt text, which describes what the picture
shows, not the look; a picture whose alt names the macOS look is
reworded. Each copy's `width` and `height` are read from its own file,
since the Omarchy settings and form have sizes of their own.

A link inside a look passage (Your look's parts, Keyboard shortcuts'
Omarchy section) is left as written: it is already that look's picture.

### 4. The pages

- Every macOS picture outside a look passage follows the switch with no
  change to its page.
- `omarchy-table` becomes the Omarchy copy of `table`; the wide
  workspace the home page and Your look show is `omarchy-workspace`, and
  both pages name it.
- Settings window shows the Omarchy Settings screen to every look today
  (under "In the Omarchy look the file is shown beside the options"). The
  picture at the top of the page now shows it to Omarchy readers, so the
  second one goes into an Omarchy passage or goes.
- The home page: the hero follows the switch (a Windows visitor sees the
  Windows window first). The "same table in its Omarchy look" picture
  stays as it is, since it shows the other look on purpose. The four
  pictures in the grid follow the switch.

### 5. Checks

`npm run check` already fails on a link to a file the site lacks, so a
copy named but not rendered fails the build. Nothing compares pixels
(design checks are never tests).

### 6. Out of scope

- A drawn title bar or menu bar around the Windows or Linux pictures.
- Pictures of the README (`macos.png`, `omarchy.png`).
- Pictures for pages that have none today.

## How it ships

One run, one pull request: the generator, the four sets rendered, the
copies in `shots.mjs`, the page changes. Igor looks at every picture
before anything is pushed, and the pictures use the Bookshop demo data.

## Decisions

- Every look gets its own pictures (Igor: "All four looks"): Windows,
  Linux (Classic) and Omarchy, beside macOS. Linux (Classic) differs from
  macOS only in key hints, and those are what a Linux reader presses.
- A committed generator makes them (Igor: "Committed generator"): an
  ignored test that asserts nothing, and a script, run by hand. Four
  looks of about 14 scenes are too many to redo by a throwaway recipe.
- A look with no copy of a picture sees the macOS picture (Igor: "The
  macOS picture"), so no page loses a picture.
- The design as presented (Igor: "Looks right"): the scenes and sizes of
  section 1, copies written by `shots.mjs` beside the dark copies, the
  home page's hero and grid following the switch while its Omarchy
  picture stays, and one pull request.
