# Tabletist agent guide

Tabletist is a small, fast, native database client (PostgreSQL,
MySQL, SQLite, and ClickHouse read-only, among others) on egui/eframe and fastframe. The design lives in
`docs/superpowers/specs/2026-09-27-tabletist-design.md`; batch plans live in
`docs/superpowers/plans/`.

## Architecture

- `src/ui/` draws views and pushes `Action`s onto `app.actions`. `App::apply`
  in `src/app.rs` applies them after drawing. Do not mutate application state
  from inside a view, apart from the value a control is editing in place
  (a field's text, a checkbox, a dropdown's choice, as egui's widgets
  write them), the cursor position a field reports, and a one-time request
  the state holds for the view (a flag such as `focus_where` or
  `database_menu_asked`), which the view that meets it takes with
  `std::mem::take` where it meets it.
- A view takes `ui::Paint` (locale, palette, look), the ids it names and a
  borrow of the state it shows (a dialog's prompt, an object tab, a
  workspace), not `App`, and returns the `Action`s it asks for; its caller
  finds that state and extends `app.actions` with them. Views that still
  take `App` move to this one at a time
  (`docs/superpowers/plans/2026-10-31-narrow-app-access.md`). A new view
  follows it, and a view never gains an `App` argument.
- The lower layer is a crate of its own, `crates/tabletist-core` (`model`,
  `edit`, `backend`, `settings`, `review`, `format`, `theme`, `keymap`, …),
  and `src/lib.rs` re-exports each of its modules, so `crate::model` means
  the same in the interface. The core does not depend on the `tabletist`
  crate, so it cannot name `crate::ui`, `crate::app`, or the text and style
  the views draw with (`crate::typography`, `crate::style`): what it needs
  from above comes in as an argument, or moves down. `theme` holds the
  palette and the looks as data, and `style` sets them up on an egui
  context; `font_files` reads fonts from the system, and `typography` draws
  with them. The core takes three data types from egui (`Key`, `Color32`,
  `FontData`) and draws nothing: its `tests/interface.rs` keeps the
  window's and the widgets' crates out of its `Cargo.toml`, and
  `egui::Context`, `Ui`, `Painter` and `Response` out of its sources. Its
  tests stand on it alone; their data (the Bookshop's structures and pages,
  outcomes, a workspace without an app) is in
  `crates/tabletist-core/src/fixtures.rs`, which `src/testing.rs`
  re-exports. The hooks the interface's tests use (`util::pin_now`, the
  backend's `sent`) and `fixtures` are under
  `cfg(any(test, feature = "testing"))`, and the root's dev-dependency
  turns `testing` on. A new module goes in the core unless it draws, sets
  up egui or drives the app.
- Database, network, and disk work runs on the backend runtime
  (`crates/tabletist-core/src/backend.rs`), never on the UI thread.
- `crates/tabletist-db` has no UI dependencies.
- `crates/tabletist-access` is programmatic access, shared by the command
  line and MCP: the requests and answers, the checks, the limits, the
  sessions, the log of calls, search, and the CLI's wire protocol. It has
  no UI dependencies and does not depend on `tabletist-mcp` or `rmcp`
  (`crates/tabletist-core/tests/legacy_mcp.rs` checks). It reaches a
  database only through its `Gateway`, which lists the connections a
  caller may name and opens one by its id, and never names `ConnectSpec`,
  `Secrets` or `HostKeys`: its `tests/secrets.rs` reads its sources. Two
  places implement the gateway and resolve credentials: the app's
  backend, and the runtime's standalone gateway
  (`crates/tabletist-runtime/src/standalone/gateway.rs`), which takes a
  password only from a profile's password file, read through the trusted
  walk (`standalone/secret.rs`), and nothing from the keychain.
- `crates/tabletist-mcp` is the deprecated MCP server, an adapter over
  `tabletist-access`: only its `protocol` module names the SDK's types,
  and its `tests/secrets.rs` keeps it from credentials too. The command
  line does not depend on it. Taking it out means deleting the crate, the
  `mcp` command in `src/entrypoint.rs` and the handshake's MCP answer; the
  spec in `docs/superpowers/specs/2026-12-20-cli-first-access-design.md`
  lists the rest. Persisted names stay as they are: `[mcp]` in
  `settings.toml`, `mcp.sock`, `mcp.key`, `mcp.lock` and `mcp.pipe` in
  the agents folder, and the pipe prefix `tabletist-mcp-`.
- The background service (`tabletist serve`, `tabletist service`) is
  `crates/tabletist-core/src/service.rs` and the modules under it: it owns
  the agents folder (`ownership`), derives what programs get as the window
  does (`programs`), checks the approvals quietly for every request
  (`backend/agents/gate.rs`), and answers `control.rs`, whose files are
  `service.sock`, `service.key` and `service.pipe`. It may only lower
  access: nothing in it approves, prompts or draws. A window it opens
  (`service/desktops.rs`) is this same program with one end of an unnamed
  pair as its standard input (`link.rs`), taken before any thread starts. No
  frame grants, and a proposal is answered only over that link, for a review
  sent on it: no endpoint or command may approve. `Program::spawn` with
  every other program a service starts holds `tabletist_db::starting::alone`. In the window the
  backend's agents part is then `backend/agents/beside.rs`, and
  `src/app/beside.rs` writes the policy files and the record as one: save
  what says what programs get with `App::save_policy_file`, never with
  `Command::Save`: beside a service it merges with what another window
  wrote (`backend/over.rs`). Its process tests run a
  fixture program with a keyring in a file, which no release has: `cargo
  test --locked -p tabletist-core --features service-fixture --test
  service`.
- Start at login is `crates/tabletist-core/src/startup.rs` and the modules
  under it: `state.rs` has the pure table of what each command does, and
  `linux.rs`, `macos.rs` and `windows.rs` each keep one entry of the
  system's, which is the only record of it. It never starts, stops or asks a
  service, and changes no entry that it finds not wholly ours. It looks
  right before each change: no system can tie the two together, so another
  program's change in between is lost. A form that a
  release wrote stays recognised. No key in `service status`'s `startup` or
  `readiness` may be named `state`: installers that are out look for it.
  `service/readiness.rs` checks what a service could read, and writes
  nothing. Only a window's button may have the system ask
  (`readiness::authorize`). Tests use stand-ins: never register an entry or
  read a keychain on a developer's computer. `packaging/ci/startup-*` and
  `installer-startup-windows.ps1` do so on disposable runners alone.
- The command line's commands are clap definitions in
  `crates/tabletist-cli/src/commands.rs`, which both programs take: the
  desktop's top level is in `src/entrypoint.rs`, `tabletist-cli`'s in
  `crates/tabletist-cli/src/standalone.rs`. `help --json`,
  `skills/tabletist/SKILL.md` and the website's command pages are checked
  against them (`tests/skill.rs`, each `tabletist-cli` line by that
  program's own definition), so a changed option fails there. `tabletist
  doctor` never connects to a database or the network.
- `crates/tabletist-cli` is the command line both programs share: the
  commands, their help, the front end and the formats, and the
  standalone `tabletist-cli` binary. It never depends on the desktop: not
  `tabletist-core`, `tabletist-mcp`, egui, a keyring, the session bus or
  the updater. Its `tests/graph.rs` holds the resolved dependency graph
  to that, and `packaging/cli/check.sh` holds the release binary's
  packages and libraries.
- `crates/tabletist-runtime` is what standalone mode runs on, on Linux,
  macOS and Windows: the trusted root and the walk to it, the profile, the
  administrator's policy read strictly, the gateway over `tabletist-db`,
  the audit log and `doctor`. The root and the audit place
  (`standalone/place.rs`) and who may own them are compiled in: no flag,
  variable or feature of a release moves them. What a trusted file is, is
  common (`standalone/trust.rs`); how a system is asked is a backend
  (`trust/{linux,macos,windows}.rs`, `audit/` likewise); who may write a
  file on macOS and Windows is pure rules over plain values
  (`standalone/acl.rs`), tested on every system. Those tests show that a
  rule is right, never that a system was read right: a native test does
  that. On Windows the policy is standalone mode's own and must be there,
  since the Windows app reads none. The design is
  `docs/superpowers/specs/2026-12-25-standalone-cross-platform-design.md`.
- Standalone mode is chosen by the program (`tabletist-cli`) or the flag
  (`tabletist --standalone`) with a `--profile`, never by what is running
  or what failed. A desktop command never falls back to it, it never
  falls back to the app, and no message offers one as a way around the
  other's refusal. It reads none of the desktop's files, its keyring or
  its endpoint. A new command says whether standalone serves it or
  refuses it (`not_in_standalone`) before anything is read. The design is
  `docs/superpowers/specs/2026-12-24-standalone-cli-design.md`.
- What a caller sent (a statement, a value, a name) goes into the log of
  calls and nowhere else: not into the app's log, and not into a protocol
  error. And nothing a database holds goes into either log: its error's
  words can quote a row, so the log of calls keeps the error's code. The
  SDK (`rmcp`, and `tracing` for its spans) and `sqlparser` write what a
  client sent to the `log` crate themselves, so the app's log takes no line
  of theirs.
- Code that depends on the database engine matches on `Driver` or `Dialect`
  and names every variant: no `==`, `!=`, `matches!` or `_` arm. A new engine
  then fails to compile wherever nobody has decided for it.
  `tests/engines.rs` finds `==`, `!=` and `matches!`. Nothing finds a `_`
  arm, or a comparison written with `Self::` in the enums' own methods.
- The workspace forbids `unsafe`. AppKit calls that cannot be made without it
  go in `crates/tabletist-appkit`, the menu bar's in `crates/tabletist-menubar`
  (its menu delegate in `src/macos/opening.rs`, and muda's Windows attach,
  which subclasses the window, in `src/windows.rs`), and SQLite calls in
  `crates/tabletist-sqlite-ffi`, behind a safe API. Each `unsafe` block and
  impl has a `// SAFETY:` note above it, or above the statement that holds
  it: those three crates deny `clippy::undocumented_unsafe_blocks`, and CI
  runs clippy on macOS and Windows for their code too. `src/macos.rs`,
  `crates/tabletist-db` and everything else stay free of `unsafe`.
- Platform code sits behind `cfg`. A fix for one platform keeps Linux, macOS,
  and Windows compiling.
- Settings and state files stay readable, backward compatible, and atomically
  written. Never log passwords, passphrases, or connection URLs with secrets.
- Prefer existing dependencies. Explain every crate in `Cargo.toml`.
- egui and winit come from the crmne forks spotifast uses; fastframe crates
  share one tag. Move each group together.

## Checks

    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace --all-targets
    RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps

On Linux, `bash scripts/test-fast.sh` is an opt-in, faster way to run the
whole workspace's tests while working. It needs `jq` and `cargo-nextest`
0.9.154 or later, and it does not replace the checks above. A run writes its
report to `target/nextest/fast/junit.xml`. A test that lacks a server or a
program it needs still passes, so look for skips after each run with
`grep -i skipped target/nextest/fast/junit.xml`, read which tests were
skipped and why, and do not count them as covered. If any of the PostgreSQL,
MySQL or SSH service URLs below is set, the script runs `cargo test` instead
and writes no report, because those tests share databases behind locks that
hold only within one process.

Database integration tests need servers: `docker compose up -d --build --wait postgres mysql ssh`, then
`TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist TABLETIST_TEST_SSH_URL=ssh://tabletist:tabletist@localhost:52222 cargo test --workspace`.
SSH agent tests also need `TABLETIST_TEST_SSH_AGENT=1` and the test key in a running agent:
`chmod 600 crates/tabletist-db/tests/ssh/id_ed25519 && ssh-add crates/tabletist-db/tests/ssh/id_ed25519`
(then `cargo test -p tabletist-db --lib ssh::tests::the_agent_lists_its_keys -- --ignored`).
Without the variables those tests print "skipped" and pass; CI runs all three suites on Linux.
Standalone mode's tests (`tests/standalone.rs` and
`crates/tabletist-cli/tests/standalone.rs`, one scenario set run against
each package's own fresh binary) need unprivileged user namespaces
(`unshare --user --map-auto`) and, for PostgreSQL, MySQL and MariaDB with
verify-full, rootless Podman with `postgres:17`, `mysql:8.4` and
`mariadb:11.4` pulled. Where those are missing they say "SKIPPED" and pass;
`TABLETIST_STANDALONE_REQUIRED=1` makes each skip a failure, as CI's
`standalone` job does:
`TABLETIST_STANDALONE_REQUIRED=1 cargo test --locked -p tabletist -p tabletist-cli --test standalone`.
Both packages must match `crates/tabletist-cli/tests/fixtures/standalone-transcript.txt`;
`TABLETIST_BLESS=1` writes it again after a deliberate change.
Those run on Linux, in a user namespace
(`crates/tabletist-cli/tests/standalone/jail.rs`). On macOS and Windows
`standalone_native.rs`, beside each `standalone.rs`, lays out the real root
and runs the programs as an ordinary user it makes. Elsewhere it says
"SKIPPED": run it only through `packaging/ci/standalone-macos.sh` or
`standalone-windows.ps1`, which refuse any machine but a disposable CI
runner (the `standalone-macos` and `standalone-windows` jobs).
The release archive of `tabletist-cli` is checked by
`packaging/cli/check.sh` and installed and run as a non-root user in a
clean `debian:stable-slim` by `packaging/cli/smoke.sh` (the `cli` job of
`packaging.yml`; its header has the `podman run` line). On macOS and
Windows `smoke-macos.sh` and `smoke-windows.ps1` do the same on the runner
itself, and refuse any machine but a disposable one.
The MySQL tests also run against MariaDB: `docker compose up -d --wait mariadb`, then the same
command with `TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53307/tabletist`
(CI's MariaDB step). A test that expects what only one of them does asks the server's version.
ClickHouse is read-only, and of programs only the command line reads it, through the app or its service: MCP, the standalone command line,
Ask, saved queries and proposals get nothing of it. Ask a driver what it does by name
(`sql_dialect`, `command_line_dialect`, `program_dialect`, `streams`, `takes_conditions` and `has_keys` in `crates/tabletist-db/src/spec.rs`),
and in code that serves the command line ask `command_line_dialect`, for any other program `program_dialect`, and never `sql_dialect`.
What each way in is served is `Transport::serves` in `crates/tabletist-access/src/service.rs`. A program's SQL goes through a second, stricter check
(`src/sql/clickhouse/program.rs` and `src/agent/clickhouse.rs`): it reads only tables that keep their own rows, which
`src/clickhouse/program.rs` asks the server about, so an engine joins its list only if it reads nothing but itself. `readonly=1` does not stop `file()`, so a person's SQL goes to the server
only through the checker in `crates/tabletist-db/src/sql/clickhouse/`: a grammar of what runs and a list of functions. A function joins
`functions.rs` only if it works from its arguments, the clock or chance, and its name is never changed. With no tab open the window shows the
server's page (`src/ui/clickhouse.rs`). CI's ClickHouse step tests the transport, connections, catalog, rows, scripts and a cell's value as a filter
(some tests make users, databases and tables, on the compose server only, once `tests/clickhouse/fixture.rs` has proven it, and one at a time): `docker compose up -d --build --wait clickhouse ssh`, then
the three variables `TABLETIST_TEST_CLICKHOUSE_URL=http://tabletist:tabletist@localhost:58123/tabletist`,
`TABLETIST_TEST_CLICKHOUSE_HTTPS_URL=https://tabletist:tabletist@localhost:58443/tabletist` and
`TABLETIST_TEST_SSH_URL=ssh://tabletist:tabletist@localhost:52222` set for both
`cargo test --locked -p tabletist-db --lib clickhouse` and `cargo test --locked -p tabletist-db --test clickhouse`
(cargo's filter matches test names, so one run does not cover both). With the same variables,
`cargo test --locked -p tabletist-core --features service-fixture --test service clickhouse` runs the command line's own commands on that server,
through a background service and through a window. CI's step runs all three and fails without the variables.
The window's own tests against the server, `cargo test -p tabletist --lib clickhouse_live` with the same variables, are not in CI.
The native keyring test is `#[ignore]`d; run it by hand on a desktop session.

A change that adds, changes or takes out a user-facing string runs
`assets/i18n/update.sh` (GNU gettext 1.0 or later), which writes the
template and merges it into every catalog; CI's `quality` job runs it
with `--check`. Each message is a whole phrase with named placeholders
(`{n}`, `{table}`), and a count goes through `ngettext`: never a sentence
glued from translated pieces. A message drawn later than it is written (a
table of names, a command's name, a word handed to `say`) is marked where
it is written with `i18n::msgid("…")`, or `pmsgid("context", "…")` for a
word with two meanings, and is a `Msgid` until it is drawn with
`.say(locale)`. A function that translates text it is handed takes a
`Msgid`, never a `&str`. A count goes to `ngettext` as it is
(`rows.len()`), never through `u32`. A new message shows in English until
its catalog has it.

Views draw text only through `TextRole`s (`src/typography.rs`); a view never
names a font, a family or a size.

Keyboard focus is drawn in one place, `src/ui/focus.rs`, for whatever has the
keyboard. A view never paints a control's focus ring: a widget that needs
another form than the default says so with `focus::hint`. Only a pane (the
tree, a grid) marks where its arrows are by itself: its cursor, its cell.

A key is spelled in `crates/tabletist-core/src/keymap.rs` (and
`keymap/overrides.rs` beside it, which lays the person's keys from
`settings.toml` over it) and nowhere else: each command with the scopes it
holds in and its keys for macOS and for Omarchy (Windows has the Mac's, with
Ctrl for Cmd, unless a line gives it keys of its own: `Binding::windows`).
`src/ui/keys.rs` and the dialogs ask the keymap whether a command's key went
down, and name no key themselves. What paints a key beside a word (a hint, a
button's shortcut) takes a `keymap::Written`, which only the keymap makes;
`tests/keys.rs` finds a key spelled by hand anywhere else. A command that is
not built yet is in the keymap with its keys and `built: false`: nothing
answers it, and nothing else can have its keys. The keymap's own tests are
generated from its data: no two commands share a key where both could be
read. Vim's modes in the SQL editor are typing, as a text field's keys are:
their letters are the engine's (`crates/tabletist-core/src/vim.rs`), and
Esc, Enter, the arrows and the field's own deleting chords are the field's;
vim's chords (`VimRedo`, `VimNormal`) are in the keymap.

The menu bar (`src/menu.rs`) shows the keymap's keys and changes none: a key
AppKit takes for a menu item goes back to egui as the same press
(`src/menu/replay.rs`), and only a click runs a command as quick open does.

## Regression tests

Add a focused regression test for every behaviour change. Choose the lowest
layer that can reproduce the bug through the production code.

- Test rules and state transitions beside the code that owns them. Reuse
  the Bookshop fixtures for core tests.
- For actions, backend requests and replies, drive `App::apply` with
  `Backend::recording()` and check the commands and resulting state.
  Leave egui out when the test needs no frame.
- When a widget alone can reproduce the bug, draw just that widget. Use
  the headless harness in `src/testing.rs` for interactions across views,
  input dispatch, focus, layout and accessibility. Exercise the actual
  event or AccessKit action when its handling is what could break.

When a workflow spans layers, keep a UI test of the interaction and cover
variations in the rule where it lives. When moving a test, account for
each assertion and show that the replacement catches the same regression
before retiring the original.

Do not weaken a lint, delete a test, or add an `allow` to make CI green
without saying why the rule does not apply.

## Pull requests

CI runs on every pull request. Packaging runs when packaging paths change.
Keep the `pull_request` and `push` path lists in `packaging.yml` in sync.

## Website

The website is an Astro site in `docs/`, on Starlight. `docs.yml` builds and
checks it on a pull request that touches it, and publishes it to GitHub Pages
from `main`. `docs/superpowers/` is not part of the site: only
`docs/src/` and `docs/public/` are. It needs Node 22.23.4 or later (CI
uses 24).

    cd docs && npm ci
    npm run check        # test, build and check, as docs.yml does
    npm run dev          # http://localhost:4321/

- Update the pages when user-visible behaviour, settings, files or keys
  change. The pages are `docs/src/content/docs/<name>.md`, served at
  `/<name>/`. `index.md` is the home page's Markdown copy (`/index.md`):
  the page itself is `docs/src/pages/index.astro`. Each page's front matter needs a
  `title` and a `description`: `llms.txt` lists them, and the build fails
  without one. The keys are `BINDINGS` in
  `crates/tabletist-core/src/keymap.rs`: `keyboard-shortcuts.md` holds
  every look's keys, its macOS column written for the classic looks
  together, and the Omarchy column, the keys of its dialogs too, in its
  Omarchy look section. `your-look.md` holds each look's own window,
  install, keyring and files, a part per look and one both Linux looks
  share; `omarchy.md`,
  `omarchy-keys.md` and `macos.md` only say where their text went. The settings pages (`settings-window.md`,
  `settings-file.md`, `connections-file.md`, `files-and-command-line.md`
  and `administrator-policy.md`) follow
  `crates/tabletist-core/src/settings.rs` and
  `crates/tabletist-core/src/paths.rs`, and a test reads
  `connections-file.md`'s example.
- The site is served at `https://tabletist.com/`. Link to a page with
  `/name/`, without the old `/tabletist/` prefix; the build fails on a link
  to a page or heading that does not exist. A heading's text is its anchor,
  and the README and the app link to some (`/download/#install-it-the-release-archive`),
  so renaming one breaks those links. A new page goes into the sidebar in
  `docs/src/sidebar.mjs`; `llms.txt` and `llms-full.txt` list only the
  pages there. When a page is split, links to its old headings keep
  working: `docs/src/moved.json` names, for each id the old page lost, the
  page and heading where it is now, `MovedAnchors.astro` sends a link
  there, and `npm run check` fails on an entry that does not land. Read
  the old page's ids from its built HTML before the split.
- The product pages (home, desktop, CLI, agents, databases, security,
  benchmarks, comparisons, changelog and others) are Astro pages in
  `docs/src/pages/`, outside Starlight, with their layout in
  `docs/src/layouts/Site.astro` and their facts in `docs/src/data/`. They
  repeat what the docs say, so a change in behaviour updates them too. The
  guides and `/download/` have a page there around their Markdown
  (`[guide].astro`, `download.astro`). Terminal output on them is recorded
  (`docs/src/data/transcripts/`), never written by hand.
- What main has and no release does is said to be so. Text with the class
  `today-only` is for the latest release and `next-only` for after the next,
  and the build publishes one of them (`docs/src/lib/release.mjs`).
  `docs/src/components/PageTitle.astro` puts a note on the docs pages it
  names. When a release is published, set `RELEASE` in
  `docs/src/data/site.ts`, add its notes to `docs/src/content/changelog/`
  and correct the file sizes in `docs/src/pages/download.astro`. When
  `RELEASE` reaches `NEXT`, the notes about waiting go away: remove their
  text, and set `NEXT` to the release after it when something waits again.
- The icon and the screenshots stay in `assets/`: `docs/scripts/repo-assets.mjs`
  copies the icon and every picture in `assets/screenshots/` into the site
  at build time. Do not copy them into `docs/`. A page shows one as
  `<a class="shot" href="/assets/images/name.webp"><img src="/assets/images/name.webp" alt="..." width="2560" height="1600" loading="lazy"></a>`,
  with the picture's size if it is not 2560 by 1600.
  The site's are lossless WebP of the Bookshop data, never a real
  project's: `docs/scripts/pictures.sh` renders every scene in every look
  (`src/shots/mock/website.rs`) as `<look>-<scene>[-dark].webp`, with
  `<look>` one of `macos`, `windows`, `linux` and `omarchy`. Look at each
  one before a push: pictures go to GitHub only once Igor has seen them.
  A page names the macOS picture, and `docs/src/markdown/shots.mjs` shows
  the look chosen in the switch its own copy, and the dark copy
  (`name-dark.webp`) in dark mode. A link inside a look's own part, or to
  another look's picture, gets its dark copy only. A link whose class is
  more than `shot` is left alone, as on `your-look.md`, which shows the
  other appearance than the reader's on purpose.
- Page titles and headings are in sentence case ("Browsing data"); a menu
  item quoted from the app keeps its own capitals.
- Two kinds of table are drawn by their header row
  (`docs/src/markdown/tables.mjs`), so the pages stay plain Markdown: a
  table whose headers are Option, Key or Menu, then Choices or Values,
  then Default or Without it, is drawn as a list, with an anchor on each row named after
  its first cell (`#rows-per-page`), and a Keys or Press column has its keys
  drawn as keycaps. Write keys there as `Ctrl+Shift+C`, joined by `+`;
  `npm test` covers how a cell is split into keys and words.
- The header's look switch (macOS, Windows, Linux (Omarchy), Linux
  (Classic)) shows one look's keys and text. A key in a sentence is ``:key[Mod+Alt+C]{omarchy="`gy`"}``: the
  label is the key in every look, with Mod as Cmd or Ctrl, and `mac`,
  `win` or `omarchy` give a look its own (in backticks, a vim sequence or
  a `:` command). Linux's classic look, `linux`, binds Windows' keys: it
  reads `win`'s value and takes none of its own. Text for some looks is
  `:look[...]{omarchy all}` or a `:::look{mac win linux all}` block, shown
  in the looks it names; name `linux` with `mac` and `win` for the classic
  looks, but not for macOS or Windows the system (the menu bar, Finder,
  the taskbar, `%APPDATA%`); `all` keeps it
  in the reading with every look written out, which pages show without
  JavaScript and the `.md` copies and `llms-full.txt` are built from
  (`docs/src/markdown/written.mjs`). Leave out `all` for a look's own
  wording of what an `all` passage beside it says for every look. A key
  with Mod that the Omarchy look sees needs an `omarchy` value, or the
  build fails; a key table's Mod follows the same rule. A key table follows
  the switch only inside a `:look` passage; outside one it is drawn as
  written, in every look. Keep a marker on one line, leave a blank line
  between a table and a closing `:::`, and write a `[` or `]` key as `\[`
  or `\]` in a label; put no marker in a heading (the build fails). A
  table row whose first cell, or a list item whose one paragraph, is made
  of `:look` passages alone is shown in their looks: name an option for
  one look `:look[**Theme** (Omarchy)]{all}:look[**Theme**]{omarchy}`,
  which keeps its anchor (`#theme-omarchy`). `npm run check` fails on a marker left as
  text, an empty page, and a `:::` a table swallowed.
- A `:::caution` aside is for what can lose work or write where it should
  not (production, read-only, edits discarded without asking); a `:::note`
  for what a reader needs before a task (a writable connection, a server
  feature). Plain paragraphs carry the rest.
- The pages name no version, so a release does not touch them.
- The paths that start `docs.yml` are listed twice, as in `packaging.yml`.
  Change them together.

## Style

- Never use em dashes. Use a full stop, comma, colon, or parentheses.
- Work on `main`, linear history, one topic per commit, each passing checks.
- Report platform coverage honestly: say when something was only compiled.

## Releasing

Tabletist uses calendar versions (`YYYY.M.RELEASE`). Use the UTC year and
month of publication, with no leading zeros. Start at 1 each month and
increment for every stable release, including hotfixes. For example,
`2026.12.9` is followed by `2026.12.10`, then `2027.1.1` for the first
release in January. Keep the counter within 1 to 99 for macOS bundle
versions. A release candidate adds `-rc1`, `-rc2`, etc. to the planned
stable version. Check the month and existing tags again before tagging
if the version was prepared in advance.

The version has one source: `version` under `[workspace.package]` in the
root `Cargo.toml`, which each package whose version is the app's takes with
`version.workspace = true`. The About window, `tabletist --version`, the log
and the Windows version details all read it at build time, and `release.yml`
takes the package file names from the tag. So the tag follows `Cargo.toml`, never the
other way round.

- The bump lands on `main` before the tag exists. Tag the commit that carries
  it, nothing earlier.
- The tag is `v` plus the version in `Cargo.toml`, character for character
  (`2027.1.1-rc1` is tagged `v2027.1.1-rc1`). `release.yml` checks this first and
  builds nothing for a tag that disagrees.
- `Cargo.toml` and `Cargo.lock` change in the same commit: every release
  build is `--locked`. The whole `Cargo.lock` diff is the `version` line of
  each package that takes the workspace's version: `tabletist`,
  `tabletist-core` and `tabletist-cli`. The other crates under `crates/`
  keep their own versions.
- Never create the release, or its tag, in the GitHub UI or with
  `gh release create`. `release.yml` creates the release from the pushed tag.
  One made by hand has no packages, and its tag points at whatever `main` was.
- Never move a tag a release was built from. If a tag went out on the wrong
  commit and nothing was built from it, delete it and tag again; otherwise
  use the next release number.
- A user-facing string that names a version ("read-only in 0.1.0") is not
  bumped with it. Check on each release whether it is still true.

1. Bump `version` under `[workspace.package]` in `Cargo.toml`, run
   `cargo update --workspace` (it updates the workspace's own entries, and
   leaves every locked dependency as it is; it would add only a package
   missing from `Cargo.lock`), commit, and get the commit onto `main`.
2. On that commit, sign and push the matching tag. For example, for
   `2027.1.1` run `git tag -s v2027.1.1 -m v2027.1.1 && git push origin v2027.1.1`.
3. `release.yml` builds Linux (x86_64, aarch64 `.tar.gz`, and `.AppImage`
   named `tabletist-<version>-<arch>.AppImage`), Windows (x64, arm64 `.zip`
   and `-setup.exe`, each with `tabletist.com`, the console program the
   `console` feature builds, beside the windowed `tabletist.exe`) and macOS (universal `.dmg`), signs `checksums.txt`
   (`checksums.txt.sig`), with the standalone command line's
   `tabletist-cli-v<version>-<target>.tar.gz` for Linux and macOS (x86_64
   and aarch64 each) and `.zip` for Windows (x64, arm64), built alone by
   `cli` and `cli-macos-build` (no portable marker, never an asset the
   updater asks for: it takes its own by exact name), publishes a GitHub release with both, then updates
   the AUR and the Homebrew tap, opens the winget-pkgs pull request and
   builds the rpm in Fedora COPR. A tag with a `-` (`v2027.1.1-rc1`) is a
   pre-release and skips all four.

Required: `TABLETIST_UPDATE_SIGNING_KEY`, an Ed25519 private key (PEM) in
the `release-signing` environment, which only `v*` tags may use. The
`sign` job signs `checksums.txt` with it and checks the signature against
`assets/update-public-key.hex`, the key the app has built in; without it,
or with another key, the release stops before anything is published. The
key is in 1Password. Never commit it, and never replace
`assets/update-public-key.hex` alone: installed copies trust only the key
they were built with. The environment's deployment rule is `v*` of type
tag, not branch: GitHub matches a branch rule against branch names only,
so with one every tag is refused and the release stops at `sign`.

Whoever can push a `v*` tag runs `release.yml` as it is at that tag, with
the key: keep `v*` tags to the owner (a tag ruleset), or give the
environment a required reviewer. `publish` creates the release as a draft
and makes it public only once `checksums.txt.sig` is attached. When only
the AUR, Homebrew tap, winget or COPR job failed, use "Re-run failed jobs":
"Re-run all jobs" builds, signs and uploads everything again, and takes
the release back to a draft while it does.

Required for a tag, the Apple secrets, which sign and notarize the macOS app:

- `APPLE_CERTIFICATE_P12` (base64), `APPLE_CERTIFICATE_PASSWORD`,
  `APPLE_SIGNING_IDENTITY`: sign the app and DMG with a Developer ID.
- `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`: notarize and staple.

`packaging/macos/signing-plan.sh` fails a tag without all six, before
anything is signed: the same job signs and notarizes the two macOS
`tabletist-cli` programs (`packaging/cli/sign-macos.sh`), and
the pages tell people a release opens without Gatekeeper
asking. A dry run without them builds an ad-hoc signed app, and a dry run
with them checks the notarized DMG as a release does. The certificate is a
Developer ID Application one; when it expires, export the new one and
replace the first three together.

Optional secrets (each step skips with a notice without its own):

- `AUR_SSH_KEY`: push `tabletist-bin` and `tabletist` to the AUR. The AUR's
  host key is pinned in `release.yml`; update it there if the AUR rotates it.
  There is no AUR account yet, so `packaging.yml`'s build of the source AUR
  package is off (`if: false`); remove that line when the key is set.
- `HOMEBREW_TAP_SSH_KEY`: the private half of a deploy key with write
  access on `tabletist/homebrew-tap`, and on nothing else.
  The job renders `packaging/homebrew/tabletist-formula.rb.in` with
  `packaging/homebrew/render.sh` and pushes it as `Formula/tabletist.rb`
  (built from the release's source archive), so change it here, never in
  the tap. GitHub's host key is pinned in `release.yml` beside the AUR's. A
  re-run of an older tag leaves the tap as it is where its formula is newer.
  The app's cask is Homebrew's own, `Casks/t/tabletist.rb` in
  Homebrew/homebrew-cask: Homebrew's autobump updates it, and a change to it
  is a pull request there.
- `WINGET_TOKEN`: a classic token with `public_repo`, as komac needs.
  `packaging/winget/komac.sh` opens a pull request adding the release to
  `Tabletist.Tabletist` in microsoft/winget-pkgs, from the token owner's
  fork, which has to exist (komac does not make it; the job fails and says
  so). It does nothing, with a notice, until the package's first version
  is in winget-pkgs (submitted by hand from `packaging/winget/render.sh`),
  or when that version is already there.
- `COPR_CONFIG`: the whole `~/.config/copr` file that
  https://copr.fedorainfracloud.org/api/ shows when logged in (login,
  username, token, copr_url). The job renders
  `packaging/rpm/tabletist.spec.in` with `packaging/rpm/render.sh` and runs
  `copr-cli build --enable-net on tabletist` with it, so the project is the
  token owner's `tabletist` (chroots Fedora 43+ on x86_64 and aarch64,
  following Fedora branching). COPR downloads the source archive the spec
  names and builds it with each Fedora release's Rust; no `.rpm` goes on
  the GitHub release, so an installed rpm is always one `dnf upgrade`
  updates, as Settings › Updates tells its user. The token lasts 180 days:
  generate a new one on that page and replace the secret before then, or
  the job fails.

Dry run without publishing: `gh workflow run release.yml -f tag=v0.0.0-dry`.
`packaging.yml` builds and installs the DMG and the Windows installer,
builds and runs the AppImage, and builds the Homebrew
formula on macOS and Linux (rendered for the latest release), whenever `packaging/` changes. It also renders the winget manifests for the latest
release and checks them against winget's schema and the downloads
(`packaging/winget/check.sh`), and installs the Windows installer with the
switches winget passes, checking the Apps list entry the manifest names.
`packaging/linux/appimage.sh` pins appimagetool and the AppImage
runtime by version and SHA-256; move them together. `packaging/winget/komac.sh`
pins komac the same way. The winget ProductCode is the installer's AppId
plus `_is1`; never change either. Locally,
`packaging/arch/render.sh` fills a PKGBUILD from a release's checksums, and
`packaging/winget/render.sh` the winget manifests.

`tabletist-cli` has a Homebrew formula
(`packaging/homebrew/tabletist-cli-formula.rb.in`) and winget manifests
(`packaging/winget/cli/`, `render.sh` and `check.sh` with `cli`) that
`packaging.yml` renders and checks and no job submits anywhere.

`packaging.yml` also builds the Fedora rpm from the commit in a `fedora`
container (its `%check` runs the tests), installs it, runs it and checks
that `rpm -qf` names its package, as the updater asks. Locally,
`packaging/rpm/render.sh` fills the spec from a release's checksums.

## Updates

`crates/tabletist-core/src/update.rs` holds the check Settings › Updates
shows and configures fastframe-update, which installs an update. The check
is one GET of `releases/latest` that sends `Tabletist/<version> (<system>;
<chip>)` and no other header of the person's: `update/check.rs` beside it
tests what goes on the wire. Tests never reach GitHub; they serve fixture JSON from a local
port (`tests/fixtures/update/latest.json`). A test harness never checks on
its own: only `App::watch_updates`, which the window calls outside a demo,
turns the schedule on.

The version that installs an update is the old one, and its helper runs
the new one, so these hold for every release, and a change to any of them
needs a release that accepts both ways first:

- `tabletist --version` prints `tabletist <version>`, and
  `--update-receipt <job>`, `--update-error <message>`,
  `--update-failure <reason>` and `--apply-update <job>` are handled by
  `fastframe_update::intercept` before clap reads the command line
  (`tests/cli.rs`). `--update-failure` is handled from the release after
  0.4.1 on; 0.4.1 and earlier refuse it. Only a helper sends it, after a
  rollback, to the copy it put back, which is the helper's own release, so
  no release meets it before it can read it.
- The receipt is confirmed once the first frame is painted, on the second
  (`entrypoint.rs`): eframe paints a frame after its `ui` returns.
- The helper starts the new version with the old one's arguments and
  `--relaunch`, a hidden flag every release accepts: it reopens the windows
  of the restart, and the SQL editors `relaunch.json` kept
  (`App::relaunched`).
- The release's file names, the markers (`packaging/tabletist-portable.txt`
  in the archives, `packaging/windows/tabletist-installer.txt` installed
  beside the app) and `checksums.txt.sig` stay as `release.yml` makes them
  (`tests/update_release.rs`).
- `assets/update-public-key.hex` changes only through
  `additional_publisher_keys`: ship the next key there, keep signing with
  the old one, and switch once installed copies trust the next.
