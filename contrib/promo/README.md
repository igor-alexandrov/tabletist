# Promotional videos from scenarios

A scenario is a TOML file: what a voice says, captions and steps, with no
times in it. The command turns it into a 1920x1080, 60 fps MP4: the app in
the light theme, large on a bright stage, a voice saying each scene's line
with subtitles under it, light music beneath, and blue cards to open and
close it, the last one asking you to download Tabletist. The design is
`docs/superpowers/specs/2026-10-24-promo-video-scenarios-design.md`.

Scenarios live in `contrib/promo/scenarios/`.

## The command

    contrib/promo/make contrib/promo/scenarios/filtering.toml [--final] [--still <seconds>...] [--frames-only] [--reuse]

It writes `target/promo/filtering.mp4` and keeps its working files in
`target/promo/filtering/`. It installs `puppeteer-core` into
`target/promo/node_modules` on its first run, so the repository has no
`package.json` and Cargo has no new crate. It needs ffmpeg, Node and Chrome
(`CHROME` names another one).

The voice is macOS's own: `say` speaks each line into
`target/promo/<name>/voice/`, so only a Mac renders a scenario's lines.
Elsewhere the video is made without them, as if they were not written. Its voice has to be installed. If it is not, the render stops and
says so: add it in System Settings > Accessibility > Spoken Content >
System voice > Manage Voices. `say -v '?'` lists the installed ones.

- `--final`: motion blur, four frames rendered and blended into each,
  never across a hard cut: a frame whose four moments would cross one
  takes them all from the cut on. A draft takes about a quarter of the
  time.
- `--still 3.5 7`: those moments as PNGs, beside the video's path, instead
  of the video.
- `--frames-only`: stops after the app's frames.
- `--reuse`: keeps the app's frames from the last run, for work on motion or
  sound only. It never changes what the steps do: to try a changed step,
  run without it.

Renders need a GPU and Chrome, and run by hand. On Linux, name the browser:
`CHROME=/usr/bin/chromium`.

## The scenario

```toml
title    = "Filtering"     # the intro card says it; the video is named after the file
database = "bookshop"      # the Bookshop fixture, or a path to a SQLite file
look     = "macos"         # or "omarchy" (see The look)
tempo    = 128             # the music's beats per minute; a scene ends on a half bar
voice    = "Ava (Premium)" # the voice that says the lines, as `say -v` names it

[intro]
say = "Here's how to find the rows you need, without writing any SQL."

[[scene]]
caption = "Open a table. It's just there."
say = "Click a table, and it's right there."
steps = [
  { open = "books" },
  { click = "Lanterns" },
  { command = "move_row", key = "down", times = 3 },
]

[[scene]]
caption = "Filter without writing SQL."
steps = [
  { command = "filter_bar" },
  { click = "Filter column" },
  { click = "title" },
  { click = "Filter operator" },
  { click = "contains" },
  { click = "Value" },
  { type = "the" },
  { press = "enter" },
  { hold = 1.0 },
]

[outro]
say = "Tabletist is free. Download it today."
```

The filter bar opens on the table's first column with `=`, so the second
scene picks `title` and `contains` from its two dropdowns first ("title"
is also a column header: the menu's item is taken, see Labels).
`scenarios/filtering.toml` is the whole video this example starts.

- `database`: `bookshop` (the default) is the Bookshop the site's
  screenshots and the MCP tests use. A path, relative to the scenario, names
  another SQLite file. A path ending in `.sql` names a SQL script instead:
  a SQLite file is made by it afresh for each run, in `/tmp` (as
  `promo-<name>.sqlite`), and the
  connection is named after the script (`Bookshop.sql` is "Bookshop").
  Every SQLite session is read-only: nothing is written to it. `bookshop-exports` is the Bookshop's exports (`orders.csv`,
  `returns.csv`, `customers.parquet` and the rest), written afresh to
  `/tmp/bookshop-exports` and opened as a Files connection, "Bookshop
  exports", read-only. It has no `[[connection]]` and no `meanwhile`.
- `[[attach]]`: a saved connection the Bookshop's exports attach, read-only,
  with the `name` SQL calls it by, the saved connection's own name
  (`connection`) and `environment`, and the server, as a `url` with its
  login. The session is given the password; the saved connection keeps
  none. The server has to be up, holding the Bookshop:

  ```toml
  [[attach]]
  name = "bookshop_development"
  connection = "Bookshop"
  environment = "dev"
  url = "postgres://tabletist:tabletist@localhost:55432/bookshop?sslmode=disable"
  ```

  The test PostgreSQL (`compose.yaml`, on port 55432) holds it once the
  Bookshop is loaded, as the integration tests load it:

  ```sh
  psql postgres://tabletist:tabletist@localhost:55432/bookshop \
    -f crates/tabletist-db/fixtures/bookshop/postgres.sql
  ```
- `start`: `connected` (the default) opens the video in its connection.
  `connections` opens it at the Connections list with nothing connected,
  for the New connection dialog to be filmed opening the Bookshop's
  exports: only `bookshop-exports` starts there, and it has no
  `[[attach]]`, since the dialog attaches. Its exports then have one more,
  the promo's own `shipments.csv`: 30,000 rows a Test reads as dated, then
  one whose date is `N/A`, which only the check in full finds.
- `[[saved]]`: with `start = "connections"`, a saved connection the dialog
  may attach: its name in the list (`connection`), its `environment` and
  its `url`, with its login, as `[[attach]]` has them.
- `tempo`: 80 to 160.
- `[[connection]]`: another saved connection to the same database, with a
  `name` and an `environment` (`local`, `dev`, `staging`, `production` or
  `none`), for a scene to switch to. It is not connected at the start, and
  it opens writable, production too: its Open read-only is unticked. Its
  session is the database's read-only one all the same.
- `meanwhile`: SQL that someone else ran on the server once the video's
  rows were loaded. A save is then answered by the real save, run on a copy
  of the file with that SQL in it (`target/promo/<name>/server.sqlite`): it
  finds the rows the SQL changed, and the conflict question comes up. Only
  that answer is given: a save that would write stops the run, since the
  file itself is never written. Each of its statements has to change a row.
  Without `meanwhile`, a save is not answered.

  ```toml
  meanwhile = "UPDATE books SET price = 17.00 WHERE id = 1"
  ```

  `scenarios/edit-safely.toml` uses both.
- `voice`: `Ava (Premium)` unless the scenario names another.
- `speak`: `true` unless the scenario says `speak = false`. Then every
  `say` is shown as subtitles and never spoken: no voice, even on a Mac,
  so any machine renders it. A line lasts as long as reading it takes,
  0.3 s a word and at least 1.6 s. Its subtitles show in a reel too.
- `music`: `"band"` unless the scenario says `music = "calm"`. Then the
  pad plays alone, quieter, for a video that is read, not heard (see
  What a video looks and sounds like). `music = "none"` makes a video
  with no sound at all, and no audio track, timed as a calm one; it needs
  `speak = false`.
- `camera`: `"follow"` unless the scenario says `camera = "still"`. Then
  the camera shows the whole window throughout, with no zoom and no
  drift, in cuts too; only the spotlight follows what is done, but where
  a shot has a `focus` (below).
- `backdrop`: `"plain"` unless the scenario says `backdrop = "dark"`, for
  macOS's look only. Then the window stands on near-black, with an indigo
  glow at the top left, a teal one at the bottom right and a faint dot
  grid, and the cards are the same; a hook's words fade from white to
  indigo.
- A shot of a still camera may have a `focus`: a rect of the window, in
  window points (`x0, y0, x1, y1`, inside 1200 by 750), that the camera
  springs in on at `zoom` (1 to 3, 1.8 unless it says), from `after`
  seconds into the shot (0.3 unless it says) until `until` seconds into it,
  or until the shot ends. Two shots in a row with the same focus hold it
  over the cut. The camera lets go of it before the outro.

  ```toml
  [[scene]]
  beats = 10
  focus = { rect = [700, 540, 1200, 680], zoom = 1.7, after = 2.0 }
  ```
- A scene has a `caption` (optional: a scene without one is a move between
  two), a `say` (optional) and its `steps`. The intro and outro cards are
  not scenes: every video has them, and `[intro]` and `[outro]` may each
  give one a `say` and `beats` (see A reel). `[intro]` may also give its
  card a `title` and a `text`.
- `say` is a line the voice says, first person and casual: what you gain,
  not what the button is called. It starts 0.2 s into its shot, as the
  steps start, and the scene lasts until it is said, with 0.4 s to spare.
  It shows as subtitles at the bottom while it is said (not in a reel,
  below), a piece of six to nine words at a time, and a shot that has one
  shows no caption. A scenario with no lines at all keeps its captions,
  and has no voice.
- A scene can be a slide instead: a feature named on a card of its own,
  with the app away. It has a `slide` (the headline) and may have a `text`
  (one line under it), and no caption and no steps:

  ```toml
  [[scene]]
  slide = "Keyboard first."
  text = "Every command has a key, and the keys are yours to change."
  ```

  A blue curtain rises over the app as for the outro, the headline rises
  word by word, its line follows a beat later, and the curtain lifts away
  for the next scene. A slide's `say` starts once the headline is up, and
  a slide that has one reads best with no `text`: the subtitles say it.
  Under a slide the drums rest, and a soft bell marks it.

## A reel

A scene can last a fixed number of beats: `beats = 4`, a positive multiple
of 0.5. That is its exact length, whatever its steps, its caption or its
line would take. A scenario made of such scenes is a reel, fast and cut on
the beat, as `scenarios/whats-new.toml` is:

```toml
[intro]
title = "More than 50 new features" # the card's title, instead of the scenario's
text  = "Tabletist 0.3"             # and its tagline
say   = "More than fifty new features."
beats = 8                           # its line may run on into the first cut

[[scene]]
label = "Quick open"                # the feature, big, under the app
beats = 4
steps = [{ command = "find_object" }, { type = "boo" }, { press = "enter" }]

[[scene]]
slide = "Vim mode"                  # a flash card
beats = 1

[outro]
say   = "Get it free."
beats = 8
```

- A shot with `beats` is a cut. Its steps are played as ever, then
  squeezed into it, leaving the last 15% for the result to show: typing
  becomes a flurry, and the pointer moves faster. Steps that take less
  than that keep their pace. A `hold` is squeezed with the rest, so a
  longer one leaves more of the cut to the result. The camera frames the
  result, close: what the steps did in the cut's last 60% (their rects,
  of the SQL editor its left, where the text is), so the end state fills
  the picture. Where none of them has a rect, it frames what they did
  earlier in the cut, and where no step has one (a key with nothing
  focused, as History's), the last change on screen. It is on that
  framing from the cut's first frame, zoomed up to 1.9 times (a narrated
  video stays at 1.25), and pushes in slowly (6%), showing nothing but
  the window. Put a `hold` where the thing the label names should stay
  in sight past the cut's middle.
- A shot's `label` names the feature in big white words in a blue pill at
  the lower left, under the window. It snaps in on the cut, alone: a cut
  shows no keycap.
- A slide with `beats` is a flash card: one big phrase on the blue,
  landing with a small punch.
- Between two scenes of fixed length, and from one to the outro, the
  picture cuts hard: no curtain moves. An intro with `title` is the hook,
  in bigger type; with `beats` it cuts hard to the first scene. The
  hook's words rise through masks one after another, a number in its
  title counts up from 0 and lands just before the voice says it, its
  `text` fades up a beat later, and the card pushes in 8%.
- A reel's lines are heard, not captioned: its cards say the same. With
  `speak = false` they are not heard, so they show as subtitles.
- The sound builds: the drums come in at the first cut, the music grows
  louder to the outro, the pad's filter opens, the kick goes to every beat
  and the hats to sixteenths at the first flash card, a snare roll runs
  through the flash cards (eighths, sixteenths in the last three beats,
  thirty-seconds in the last), and a noise riser climbs into the outro.
  The outro lands on a hit: a deep kick, a crash and the bell, and the
  last chord rings out. The music goes 14 dB down under the voice, and
  the crash has died away 30 dB by the time the end card's line starts,
  0.6 s after the hit.

A scenario with no `beats` sounds and moves as before.

## The look

`look = "macos"` (the default) films the app in the macOS look, in the
light theme, under its title bar. `look = "omarchy"` films it in the
Omarchy look, in Tokyo Night as the site's screenshots show it: no title
bar, and the window is square, in Hyprland's 2 px border of the accent, on
a dark desk. The rest of the video follows it: the cards are Tokyo Night
with the icon in its own blue, every word is in JetBrains Mono, the label,
keycaps, subtitles and address are square boxes edged in the accent, a
hook's number is in the accent, and a flash card ends in a block cursor.
`scenarios/whats-new-omarchy.toml` is the What's new reel in it.

The steps press the look's keys. On Omarchy many are vim's letters or a
line of the `:` prompt, and a `command` presses them as they are spelled:
`delete_row` is `dd`, `review_sql` types `:diff` and Enter. A `press`
takes the same: `{ press = "==" }` formats the line under the cursor in
the SQL editor's normal mode. A new SQL tab's editor takes typing at once;
Esc goes to normal mode (a second Esc where the completions are open).

## What a video looks and sounds like

- The intro is a full-bleed blue card (the icon's gradient) with the icon,
  the `title` and the tagline in bold white. Its curtain lifts away to the
  app.
- The app fills most of the picture, about 1700 pixels wide, on a light
  stage with a soft shadow. The camera stays plain: it moves in gently
  (1.25 times at most) on what is happening, and back out to the whole
  window when the action stops. With `camera = "still"` it never moves.
  Nothing is dimmed.
- Keycaps spring in for a `command` (not in a reel's cuts), above the
  subtitles when there are some. The pointer moves on a slight arc and clicks with a blue ripple.
- The outro is the blue card again: "Download Tabletist. It's free.", the
  engines and the platforms, and `igor.works/tabletist` in a white pill.
  In Omarchy's look, `[outro]` may name a `wallpaper`: a picture, relative
  to the scenario or from the home folder (`~/`), that fills the card,
  darkened a little, with the words on a frosted Tokyo Night panel edged
  in the accent. Omarchy's own are in
  `~/.local/share/omarchy/themes/<theme>/backgrounds/`; they are not in
  this repository, so a scenario that names one renders only where they
  are installed.
- The voice is evened out by a slow, gentle compressor, lifted a little
  round 3 kHz, and given a short, quiet room of its own.
- The music is synthesized, light and upbeat, in the scenario's tempo: an
  airy pad, a round bass on the beat, a crisp pluck, a light kick, a clap
  on beats 2 and 4, and hats. It goes down 10 dB under the voice, and a
  little under each click and key. The mix is set to -14 LUFS in two
  passes (measured, then one gain for all of it), with true peaks at
  -1.5 dBTP at most: where the gain would lift a peak past that, a
  limiter takes the few peaks down first. The same scenario always gives
  the same sound, to the sample.
- `music = "calm"` keeps the pad alone: no bass, drums, claps, hats or
  plucks, no snare roll or riser, no bells and no outro hit, and a reel's
  lift and limiter are skipped. It plays at 0.5 instead of 0.85, and the
  mix is set to -20 LUFS instead of -14 (the true peak is still at most
  -1.5 dBTP). Typing, keys and keycaps make no sound; only the clicks
  are heard. With no beat to land on, a scene ends once its steps have
  settled and its line is read, not on the next half bar, and the next
  scene, if it is a shot without `beats`, sets off 0.6 s before that
  line ends; its own line shows once the one before has been read. In
  any video, a line read (`speak = false`) has no 0.4 s of room after
  it, the video ends no sooner than 1.2 s after the last line read, and
  an outro of fixed `beats` that a line read runs past stops the run.

## Where a video starts

Before the first step, the runner sets the scene up, and none of it is
filmed: a saved connection named after the database (`Bookshop`, or the
file's stem), Dev environment, connected; the scenario's other connections
saved; the tree showing the main schema; nothing open; the row panel
hidden, so the grid has the window's width. The
window is 1200x750 points at scale 2. The setup may apply actions; the steps
never do.

## The steps

| Step | What happens |
|---|---|
| `open = "<object>"` | The pointer goes to the object in the tree and clicks it. |
| `click = "<text>"` | The pointer goes to the node with that label, or else to the painted text (a grid's cell is not a node), and clicks there. |
| `pick = "<text>"` | Clicked as a `click` is, and the folder picker that button opens is answered with the Bookshop's exports: the window shows the folder chosen, and read. What it clicks must open a folder picker, not a file picker: one that opens none, or a picker for files, stops the run. Only a `database = "bookshop-exports"` scenario picks. |
| `scroll = "<text>"` | The pointer goes over what scrolls, and a trackpad's swipe brings the node with that label (found as a `click` finds it) into view, a little a frame, with some room past it; one that fits only with less room comes in whole, with what room there is, and one taller than the view is brought to its top. Name a widget inside a scroll area: the swipe scrolls what holds it. A label already in view stops the run: the step would change nothing. So does one still out of view where what holds it scrolls no further, or that a swipe does not move. |
| `command = "<id>"`, `key = "<keys>"`, `times = n` | The command's keys are pressed, `times` times (1 by default): one chord, a few keys one after another (`dd`), or a `:` line and Enter. The id is the one `settings.toml` uses. `key` picks one of the command's keys in the look, spelled as `settings.toml` spells keys; without it, the first. The keycap is shown. |
| `press = "<keys>"`, `times = n` | Keys that no command holds where the keyboard is (Enter in a field, Backspace, vim's `==`), spelled as `settings.toml` spells keys. |
| `type = "<text>"` | Typed into what has the keyboard, a character at a time. A newline is Enter. |
| `hold = <seconds>` | The picture stays, beyond the scene's own time. The app's clock waits as long: a question takes no answer in its first half second. |

A scenario has no times in it. The director decides them.

A `press` that the keymap holds where the keyboard is does what the app does
with it, with no keycap. If you want the keycap, write a `command`.

### Labels

- A `click` names an accessibility node's label, or else text painted on
  screen, for example a grid cell's value.
- An `open` takes only an item of the sidebar tree, by its name alone: the
  tree's items are called "books, table", and `open = "books"` takes that.
- A text field is named by its text too: `click = "bookshop_2"` takes the
  field holding it, not the run of text inside it. A label beside a field,
  tied to it as its name, names the field: Omarchy's `click = "name"`
  takes the connection dialog's Name field, not the word.
- When several nodes share a label, a click takes the only one that sits in
  a popup or menu over the window. Otherwise the run stops, and lists each
  candidate's role and rect. Name another label to tell them apart.

### A step that fails

Every click, key and typed character has to change what is on screen. A
command that does not hold where the keyboard is, a `type` with nothing to
take it, or a label that is not there stops the run.

The message starts with the file, the scene and the step, for example:

    /path/to/contrib/promo/scenarios/overview.toml, scene 2, step 3: the step changed nothing on screen

(Scenes and steps count from 1.) The frames written up to the failing step
are in `target/promo/<name>/frames/`. Open the last one to see where the app
stood.

## Checking a scenario

Start with `--frames-only`: it plays the steps and writes the frames, and
that is where a scenario goes wrong. Once it passes, render. While tuning
the look and the sound, add `--reuse` to skip the steps.

`scenarios/smoke.toml` is a few seconds: an open, a click, a command and a
hold. Use it to check that the pipeline works.

## The 0.11 feature videos

`scenarios/0.11/` holds six short videos of features new in 0.11, each in
both looks (`<name>.toml` for macOS, `<name>-omarchy.toml`): selection
totals, filter by a cell's value, the rows pointing at a row, when a
UUIDv7 or ULID was made, colour swatches, and SQL tabs that come back.
They are about 12.5 s each, silent (`music = "none"`) with their lines as
subtitles, filmed by a still camera that zooms in on the feature, on the
dark backdrop in macOS's look and ending on an Omarchy wallpaper in
Omarchy's. Their database, `Bookshop.sql`, is the Bookshop with the
columns and tables the features need.

```sh
for f in contrib/promo/scenarios/0.11/*.toml; do contrib/promo/make "$f" --final; done
```
