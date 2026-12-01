# Files join video, redone: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Film the Files join video again, slower and explained. It shows a Files connection made from the Connections list, a saved PostgreSQL attached in its Join section, a CSV that won't read mended in the dialog, and the join run. The words are subtitles with no voice, the music is a quiet pad, and every promo video's text is smaller.

**Architecture:** There are three runs, each one PR.
- **Run 1** changes only the pipeline: two scenario keys (`speak = false`, `music = "calm"`), the director's timing for unspoken lines, the calm bed and its loudness, and smaller type in `index.html`.
- **Run 2** teaches the runner to film the connection dialog:
  - a start with nothing connected;
  - a `Live` that opens a session at each `Connect` and answers a Files `Test`;
  - answers to the folder pick and the source read;
  - a `scroll` step;
  - a promo-only CSV that fails its check.
- **Run 3** writes the two scenarios, films them and checks the stills.

**Tech Stack:**
- Rust: `src/promo`, `tabletist_db` Files and DuckDB, egui kittest harness.
- Node: `contrib/promo/director.js` and `audio.js` (WebAudio in Chrome), `render.cjs` (puppeteer-core, ffmpeg).

---

## Decisions this plan rests on (Igor's answers, 2026-12-01)

- Words are **subtitles only, no voice**. They are written as each scene's `say`, and `speak = false` keeps them silent.
- Music is a **quiet, calm bed**: the pad alone, with no drums, claps, plucks, rolls, risers, bells or outro hit. It is mixed quieter than the voiced videos.
- Text is **smaller everywhere**: the shared styles in `contrib/promo/index.html` change, so every promo video changes.
- The video shows, in order:
  1. creating the Files connection;
  2. attaching the saved PostgreSQL Bookshop;
  3. a CSV that won't read, and its fix;
  4. the join query.
- No design or pixel check becomes a test (memory: no design checks in tests). The look is checked by eye on ffmpeg stills.
- Videos and stills stay local, and only Bookshop data is shown.

## Facts the tasks rely on (from reading the code)

**The runner today**
- `Film::start` (`src/promo/runner.rs:145`) always connects the scenario's database before the first frame.
- `Live` (`src/promo/live.rs`) answers every `Command::Connect` from one connection it opened in advance, and answers no `Command::Test`.
- The harness backend is `Backend::recording()`:
  - `read_source` only pushes to `backend.sources_read` (`crates/tabletist-core/src/backend.rs:908`);
  - `pick_folder` returns without an event (`backend.rs:866`).

**The real backend's Files Test** (`backend.rs:2407-2487`)
1. `Connection::open_files_to_test_with(&spec, &attaching, &host_keys, None)`, then `connection.read_files()`.
2. It emits `Event::FilesTested { request, result }`.
3. Then, for each name in `read.checks`, it emits `Event::FileChecked { request, failure: connection.check_file(&name).await.ok().flatten(), left }`.

**The connection dialog's labels.** Omarchy lowercases every look label (`theme.rs:671`).
- New connection: `"New connection"` (command `new_connection`).
- Type: `"Files"`, which also names the Source kind once chosen.
- macOS folder: there is no typed field. The `"Choose a folder"` button opens a native picker. The form keeps `pick_request`, and a test answers it with `Event::FilePicked`, then `Event::SourceRead` for `FilesFound::Reading(request)` (`src/ui/partial_test_tests.rs:35-72`).
- Omarchy folder: a typed field, reached with Tab. Leaving it reads the source.
- Join section, closed: `"Join with saved connections, None attached, optional"`.
- Join row: `"Attach Bookshop dev"`. Ticking it names the attachment after the database (`bookshop`). The name is a text field whose accesskit value is the name.
- Test: `"Test"`. Its status reads `"Read 7 of 8 files · shipments.csv failed"`.
- Failure banner: `"shipments.csv couldn't be read. Row 30,001 has 'N/A' in shipped_on, a date column."` Its buttons are `"Read shipped_on as text"`, `"Read 'N/A' as empty"` and `"Skip shipments.csv"`.
- macOS footer: `"Save & Connect"`. Omarchy has no such button; use the command `form_save_and_connect` (ctrl+enter).
- The macOS dialog keeps 885 pt of room, but the window is 750 pt. Join sits below the fold, hence the `scroll` step.

**What makes a CSV fail.** A Test reads the first 20,000 rows, so a value past them that its column's type can't take is found only by the check in full. That check gives a `Why::Value`, which the three fixes mend (`crates/tabletist-db/tests/files_check.rs:16-110`). The promo writes such a file of its own, `shipments.csv`, so the shared fixture and `returns.csv` (which the join reads) stay as they are.

**The pipeline** (`contrib/promo`)
- `director.js` `spoken()` throws when a `say` has no `speech`.
- A video is a reel only when some scene has `beats`, and a reel has no subtitles (`director.js:568, 594`).
- `render.cjs` normalises every mix to -14 LUFS (`render.cjs:97-178`), so a pad-only bed would be raised as loud as a voiced video unless the target changes.
- `index.html:528` hard-codes a one-line subtitle height of 82 px for the label's place.

## Branches

PR #404 holds the runner's `bookshop-exports` and `[[attach]]` support that Run 2 builds on.
- If #404 is merged when a run starts, branch from `main`.
- If not, stack the run's branch on `claude/promo-files-join-video-777073`, and say so in the PR.

Check that the PR is open before every push (memory: Igor merges on green unannounced).

---

# Run 1: subtitles without a voice, a calm bed, smaller text

### Task 1: Scenario keys `speak` and `music`

**Files:**
- Modify: `src/promo/scenario.rs`: `File` (297-316), `Scenario` (41-62), `parse()` (185-295), tests (570+)
- Modify: `src/promo/runner.rs`: `Record` (33-51), `film()` (708-712)

- [ ] **Step 1: Write the failing tests** (in `scenario.rs`'s `mod tests`)

```rust
#[test]
fn a_scenario_may_keep_its_lines_unspoken_and_its_music_calm() {
    let scenario = parse(
        "speak = false\nmusic = \"calm\"\n[[scene]]\nsay = \"Open a folder.\"\nsteps = [{ hold = 1 }]\n",
    )
    .unwrap();
    assert!(!scenario.speak);
    assert_eq!(scenario.music, Music::Calm);
    let spoken = parse("[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap();
    assert!(spoken.speak);
    assert_eq!(spoken.music, Music::Band);
}

#[test]
fn the_music_is_the_band_or_calm() {
    let error = parse("music = \"loud\"\n[[scene]]\nsteps = [{ hold = 1 }]\n").unwrap_err();
    assert!(error.contains("music"), "{error}");
}
```

- [ ] **Step 2: Run them and see them fail**

Run: `~/.cargo/bin/cargo test --lib promo::scenario`
Expected: compile errors because `speak`, `music` and `Music` don't exist.

- [ ] **Step 3: Implement**

In `scenario.rs`:

```rust
/// The music under the video: the band, which builds, or a calm bed,
/// the pad alone, for a video whose words are read, not heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Music {
    #[default]
    Band,
    Calm,
}
```

- Add `pub speak: bool` and `pub music: Music` to `Scenario`, with doc comments.
- Add them to `File` as `#[serde(default = "yes")] speak: bool` and `#[serde(default)] music: Music`, where `fn yes() -> bool { true }`.
- Copy both in `parse()`.
- An unknown `music` value is refused by serde with "unknown variant", and its message names the key `music`. If the message doesn't, map it in `parse()` to `format!("music: {error}")`.

In `runner.rs`:
- Add `speak: bool` and `music: scenario::Music` to `Record` (it derives `Serialize`; `Music` serialises as `"band"` or `"calm"`).
- Set them in `film()` next to `tempo` and `voice`.

- [ ] **Step 4: Run the tests again**

Run: `~/.cargo/bin/cargo test --lib promo::scenario && ~/.cargo/bin/cargo test --features shots --lib promo`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/promo/scenario.rs src/promo/runner.rs
git commit -m "Let a promo scenario keep its lines unspoken and its music calm"
```

### Task 2: The director times an unspoken line as reading time and shows it as subtitles

**Files:**
- Modify: `contrib/promo/director.js`: `spoken()` (132-136), `place()`, `schedule()` (568-594)
- Test: `contrib/promo/director.test.js`

- [ ] **Step 1: Write the failing tests.** Follow the file's own record builder, as the test "a spoken shot shows its line as subtitles" (337-348) does.

```js
test("an unspoken line is read: subtitles, no voice, as long as reading it", () => {
  const record = recordWith({ speak: false, scenes: [shot({ say: "Pick the folder: each file becomes a table." })] });
  const timeline = schedule(record);
  assert.deepEqual(timeline.voices, []);
  assert.equal(timeline.subtitles.map(s => s.text).join(" "), "Pick the folder: each file becomes a table.");
  const scene = timeline.scenes[0];
  assert.ok(scene.to - scene.from >= READ_WORD * 8, "the scene lasts while the line is read");
});

test("an unspoken line needs no speech file", () => {
  const record = recordWith({ speak: false, scenes: [shot({ say: "Test it." })] });
  assert.doesNotThrow(() => schedule(record));
});
```

`recordWith` and `shot` are the helpers the file already uses for spoken shots; reuse whichever names it has. Export `READ_WORD` from `director.js` if it isn't exported.

- [ ] **Step 2: Run them and see them fail**

Run: `node --test contrib/promo/director.test.js`
Expected: FAIL, "say has no speech" thrown from `spoken()`.

- [ ] **Step 3: Implement**
- `spoken(owner, record)`: when `record.speak === false`, return `{ text: owner.say, file: null, seconds: Math.max(READ_LEAST, READ_WORD * words(owner.say)) }`.
- Pass `record` in from every caller in `place()`.
- `schedule()`:
  - `voices: voices.filter(v => v.file)`;
  - `subtitles: reel && record.speak !== false ? [] : subtitles(voices)`.
- Add `speak` and `music` to what `schedule()` returns, next to `tempo` (573-576).

- [ ] **Step 4: Run the tests again**

Run: `node --test contrib/promo/director.test.js`
Expected: PASS. Every old test passes as well, because `speak` is undefined there and treated as true.

- [ ] **Step 5: Commit**

```bash
git add contrib/promo/director.js contrib/promo/director.test.js
git commit -m "Time an unspoken promo line as reading it, and show it as subtitles"
```

### Task 3: render.cjs makes no speech for an unspoken video

**Files:** Modify `contrib/promo/render.cjs`: `speak()` (47-80).

- [ ] **Step 1:** At the top of `speak(record, work)`, add `if (record.speak === false) return;` before the off-Mac branch that deletes every `say` (52-56). Off a Mac an unspoken video keeps its subtitles.
- [ ] **Step 2:** Check it by hand. There is no test harness for render.cjs. Run it on a scenario with `speak = false` (Task 7) and confirm that no `voice/` folder is written: `ls target/promo/<name>/voice` fails.
- [ ] **Step 3: Commit** with Task 4.

### Task 4: A calm bed, quieter

**Files:**
- Modify: `contrib/promo/audio.js`: `renderAudio()` (29-76), `band()` (219-267)
- Modify: `contrib/promo/director.js`: `sounds()` (533-552)
- Modify: `contrib/promo/render.cjs`: the loudness target (97-178)
- Test: `contrib/promo/director.test.js` (sounds only; audio.js has no tests, as it needs Chrome)

- [ ] **Step 1: Write the failing test**

```js
test("a calm video rings no bell and lands no hit", () => {
  const record = recordWith({ music: "calm", speak: false, scenes: [shot({ say: "Test it." })] });
  const kinds = schedule(record).sounds.map(s => s.kind);
  assert.ok(!kinds.includes("bell") && !kinds.includes("hit"), kinds.join(","));
});
```

- [ ] **Step 2:** Run `node --test contrib/promo/director.test.js`. Expected: FAIL, because the outro rings a bell.
- [ ] **Step 3: Implement**
- `director.js` `sounds()`: push the slide and outro bells (548-549) and the `hit` (550) only when `record.music !== "calm"`. Clicks and keys stay.
- `audio.js` `renderAudio()`: `const calm = timeline.music === "calm";`. With calm:
  - use `MUSIC_CALM = 0.5` in place of `MUSIC`;
  - skip `lift()` (56) and the limiter (42).
- `audio.js` `band()`: after `pad()` (240), `if (calm) continue;` skips bass, kick, clap, hats and plucks. Gate the reel build on `!calm`: `if (build && !calm)` at 258. Keep the outro `pad(LAST)` and skip its `bass`.
- `render.cjs`: the two-pass loudnorm target becomes `timeline.music === "calm" ? -20 : -14` LUFS. Keep the true-peak limit. Read `timeline.music` from `timeline.json`, which `schedule()` now carries.
- [ ] **Step 4:** Run `node --test contrib/promo/director.test.js`. Expected: PASS.
- [ ] **Step 5: Commit**

```bash
git add contrib/promo/audio.js contrib/promo/director.js contrib/promo/director.test.js contrib/promo/render.cjs
git commit -m "Give an unspoken promo video a calm, quieter bed and no speech"
```

### Task 5: Smaller type in every promo video

**Files:** Modify `contrib/promo/index.html`: the styles (36-142) and `drawLabel` (517-533).

- [ ] **Step 1: Change the sizes.** Each new size is about 0.65 of the old one, and padding and margins scale with it.

| Selector | Now | New |
| --- | --- | --- |
| `.name` | 132 | 88 |
| `#intro.hook .name` | 172 | 112 |
| `.tag` | 46 | 32 |
| `#intro.hook .tag` | 54 | 36 |
| `.small` | 36 | 26 |
| `.url` | 42 | 30 (padding 12px 28px 13px) |
| `.headline` | 124 | 84 |
| `#text` | 52 | 36 |
| `#flash .phrase` | 176 | 120 |
| `#label` | 76 | 44 (padding 12px 28px 15px) |
| `#line` (caption) | 54 | 36 (padding 7px 20px 9px) |
| `#key` | 44 | 30 (padding 8px 18px) |
| `#sub` (subtitles) | 44 | 32 (padding 9px 22px 11px; max-width 1200px) |
| `.omarchy .name` | 112 | 74 |
| `.omarchy #intro.hook .name` | 136 | 90 |
| `.omarchy .headline` | 104 | 70 |
| `.omarchy #flash .phrase` | 140 | 96 |
| `.omarchy .tag` | 40 | 28 |
| `.omarchy #intro.hook .tag` | 48 | 32 |
| `.omarchy .small` | 32 | 22 |
| `.omarchy #label` | 64 | 38 |

The icons scale too: `.card svg` goes from 200 to 140 and `#intro.hook svg` from 150 to 100.

- [ ] **Step 2: Stop hard-coding the subtitle height.** In `drawLabel` (528), put the pill above the drawn subtitle by its measured height, as `drawCaption` already does with `below`:

```js
const sub = $("sub");
const high = overlaps && sub.style.opacity !== "0";
el.style.bottom = `${high ? 52 + sub.offsetHeight + 16 : 17}px`;
```

`overlaps` stands for the condition the function already computes from `T.subtitles`; keep its name.

- [ ] **Step 3: Check by eye; this is not a test.** Render stills of a reel and of a narrated video in both looks:

```bash
CHROME=/usr/bin/chromium contrib/promo/make contrib/promo/scenarios/whats-new.toml --still 1 4 12
CHROME=/usr/bin/chromium contrib/promo/make contrib/promo/scenarios/whats-new-omarchy.toml --still 1 4 12
CHROME=/usr/bin/chromium contrib/promo/make contrib/promo/scenarios/edit-safely.toml --still 3 10
```

Open the PNGs in `target/promo/`. Nothing should overlap or clip at the bottom, and each title should fit on one or two lines. Adjust the values in the table above if not.

- [ ] **Step 4: Commit**

```bash
git add contrib/promo/index.html
git commit -m "Set every promo video's words smaller"
```

### Task 6: Document the keys

**Files:**
- Modify: `contrib/promo/README.md`, next to `voice` (127) and the music paragraph (256-263)
- Modify: `docs/superpowers/specs/2026-10-24-promo-video-scenarios-design.md` (82-110, 411-426)

- [ ] **Step 1:** Write the README bullets.
  - `speak = false`: each `say` is shown as subtitles and never spoken. A line lasts as long as reading it takes (0.3 s a word, at least 1.6 s). There are subtitles even in a reel.
  - `music = "calm"`: the pad alone, with no drums, plucks, bells or outro hit, mixed to -20 LUFS instead of -14.
  - Note the new type sizes wherever the README gives a size.
- [ ] **Step 2:** Add the two tests to the spec's test list.
- [ ] **Step 3:** Commit: `git commit -m "Document unspoken lines and the calm bed"`.

### Task 7: Ship Run 1

- [ ] Run `~/.cargo/bin/cargo fmt`, `~/.cargo/bin/cargo clippy --features shots --all-targets`, `~/.cargo/bin/cargo test --features shots --lib promo` and `node --test contrib/promo/director.test.js`. All must pass.
- [ ] Ask Igor before pushing and opening the PR. Stop here: Run 1 ships alone (memory: ship in steps).

---

# Run 2: the runner films the connection dialog

### Task 8: A start with nothing connected, and saved connections to attach in the dialog

**Files:**
- Modify: `src/promo/scenario.rs`: a `start` key and `[[saved]]`; validation and tests
- Modify: `src/promo/runner.rs`: `Film::start`

The design:
- `start = "connections"` films from the Connections list with nothing connected. It is allowed only with `database = "bookshop-exports"`, whose folder the dialog will open.
- `[[saved]]` is a saved connection that the scenario does not attach: `{ connection, environment, url }`. It is allowed only with `start = "connections"`.
- `[[attach]]` is refused with `start = "connections"`, because the dialog does the attaching.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn the_exports_can_start_at_the_connections_with_saved_ones_to_attach() {
    let scenario = parse(
        "database = \"bookshop-exports\"\nstart = \"connections\"\n\
         [[saved]]\nconnection = \"Bookshop\"\nenvironment = \"dev\"\n\
         url = \"postgres://tabletist:tabletist@localhost:55432/bookshop?sslmode=disable\"\n\
         [[scene]]\nsteps = [{ hold = 1 }]\n",
    )
    .unwrap();
    assert_eq!(scenario.start, Start::Connections);
    assert_eq!(scenario.saved[0].connection, "Bookshop");
    for (text, said) in [
        ("database = \"bookshop\"\nstart = \"connections\"\n", "only the Bookshop's exports start at the connections"),
        ("database = \"bookshop-exports\"\n[[saved]]\nconnection = \"B\"\nenvironment = \"dev\"\nurl = \"postgres://localhost/b\"\n", "a [[saved]] is for start = \"connections\""),
        ("database = \"bookshop-exports\"\nstart = \"connections\"\n[[attach]]\nname = \"b\"\nconnection = \"B\"\nenvironment = \"dev\"\nurl = \"postgres://localhost/b\"\n", "starting at the connections, the dialog attaches: no [[attach]]"),
    ] {
        let error = parse(&format!("{text}[[scene]]\nsteps = [{{ hold = 1 }}]\n")).unwrap_err();
        assert_eq!(error, said);
    }
}
```

- [ ] **Step 2:** Run `~/.cargo/bin/cargo test --lib promo::scenario`. Expected: FAIL (compile).
- [ ] **Step 3: Implement**

```rust
/// Where the video starts: in the connection, connected, or at the
/// Connections list with nothing connected, for the dialog to be filmed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Start {
    #[default]
    Connected,
    Connections,
}

/// A saved connection the dialog may attach: its name in the list, its
/// environment and how it is reached.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    pub connection: String,
    pub environment: Environment,
    pub url: String,
}
```

- Add `start: Start` and `saved: Vec<Saved>` to `File` (`#[serde(default)]`) and to `Scenario`.
- Validate in `parse()` next to the `[[attach]]` checks, with the three messages the test names. Also check each `[[saved]]` the way `[[attach]]` is checked: a non-empty connection, a unique connection name and a URL that parses.

In `Film::start`, when `scenario.start == Start::Connections`:
- Upsert one `SavedConnection` per `[[saved]]`, with `PasswordMode::None` and the URL's spec, as the `[[attach]]` loop does now. Keep each one's `Secrets` in `logins: HashMap<ConnectionId, Secrets>` and give that map to `Live` (Task 9).
- Do not upsert the exports' own connection and do not apply `Action::Connect`. Show the Connections list: apply the action that the `connections` command applies; `Action::ShowConnections` is one name to look for in `keymap.rs:1562`.
- Skip the read-only assert. It runs after the dialog's Save & Connect, in Task 9.
- Write the exports folder as now (`clear_exports`, `write_bookshop_files`), plus `shipments.csv` (Task 12).

- [ ] **Step 4:** Run `~/.cargo/bin/cargo test --features shots --lib promo`. Expected: PASS.
- [ ] **Step 5: Commit:** `git commit -m "Let a promo video start at the Connections list, with saved connections to attach"`.

### Task 9: `Live` opens a session at each `Connect`, and answers a Files `Test`

**Files:** Modify `src/promo/live.rs`.

Do Task 12 first: this task's test writes its `shipments.csv`, through `super::super::runner::write_shipments` from `live.rs`'s tests, which is `pub(super)`.

Today `Live` holds one `Connection`. After this task:
- It holds `Option<Connection>` and `logins: HashMap<ConnectionId, Secrets>`.
- Every `Command::Connect` opens a new connection from the command's own `spec` and `attach`, so whatever the dialog saved (its overrides, its attachments) is what the session reads.
- `pump` answers a command with a list of events.

- [ ] **Step 1: Write the failing test.** It lives in `live.rs` under `#[cfg(test)]` and goes through `tabletist_db` directly, so it needs no harness.

```rust
#[test]
fn a_files_test_says_what_it_read_and_then_each_check() {
    let dir = tempfile::tempdir().unwrap();
    tabletist_db::fixtures::write_bookshop_files(dir.path()).unwrap();
    super::super::runner::write_shipments(dir.path()).unwrap(); // Task 12
    let spec = ConnectSpec::files(tabletist_db::files::Source::Folder(dir.path().into()));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let events = test_files(&runtime, RequestId(7), &spec, &[]);
    let Event::FilesTested { result: Ok(read), .. } = &events[0] else { panic!("{events:?}") };
    assert_eq!(read.failed, Vec::new());
    let failures: Vec<_> = events[1..]
        .iter()
        .filter_map(|event| match event {
            Event::FileChecked { failure: Some(failure), .. } => Some(failure.file.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(failures, ["shipments.csv"]);
}
```

Use the request id type that `Command::Test` carries, constructed as other tests in `crates/tabletist-core` do.

- [ ] **Step 2:** Run `~/.cargo/bin/cargo test --features shots --lib promo::live`. Expected: FAIL (compile).
- [ ] **Step 3: Implement**

```rust
/// A Files connection's Test, as the backend answers it: what it read,
/// then each file checked to its end.
fn test_files(
    runtime: &tokio::runtime::Runtime,
    request: RequestId,
    spec: &ConnectSpec,
    attaching: &[Attaching],
) -> Vec<Event> {
    runtime.block_on(async {
        let connection = match Connection::open_files_to_test_with(spec, attaching, &HostKeys::default(), None).await {
            Ok(connection) => connection,
            Err(error) => return vec![Event::FilesTested { request, result: Err(error) }],
        };
        let read = connection
            .read_files()
            .await
            .unwrap_or(Err(tabletist_db::Error::Unsupported("only a Files connection reads files")));
        let checks = read.as_ref().map(|read| read.checks.clone()).unwrap_or_default();
        let mut events = vec![Event::FilesTested { request, result: read }];
        let mut left = checks.len();
        for name in checks {
            left -= 1;
            let failure = connection.check_file(&name).await.ok().flatten();
            events.push(Event::FileChecked { request, failure, left });
        }
        let _ = connection.close().await;
        events
    })
}
```

- `attaching_of(attach: &[AttachTo], logins) -> Vec<Attaching>`: for each `AttachTo` with `saved: Some(saved)`, build `Attaching { name, spec: saved.spec.clone(), secrets: logins.get(&saved.id).cloned().unwrap_or_default() }`. A `None` is an error that the runner panics on.
- `Command::Test { request, spec, attach, .. }` with `Driver::Files` becomes `test_files(...)`. Any other driver gets `Event::Tested { request, result: Ok(()) }`; match every `Driver` variant by name (`tests/engines.rs`).
- `Command::Connect { session, request, spec, access, attach, .. }`:
  - open with the `Live::open` code, given `&spec` and `attaching_of(attach)`;
  - store the connection in `self.connection`;
  - answer `Event::Connected { driver: connection.driver(), access: *access, .. }`;
  - a failure answers `Event::ConnectFailed { session, request, error }`.
- `Command::StopCheck`: no answer, because the checks above ran to the end already.
- Every other command takes `self.connection.as_ref()`. With `None`, `pump` returns `Err("the app asked {command:?} before it connected")`.
- `pump` pushes each command's events in order: `first`, then the rest.
- `Live::open` stays for `Start::Connected`. Add `Live::idle(logins)` for `Start::Connections`.
- After the first `Connected` from the dialog, assert the session is read-only, as `Film::start` does now. Keep the message "the session is not read-only".

- [ ] **Step 4:** Run `~/.cargo/bin/cargo test --features shots --lib promo`. Expected: PASS. Then film the old `files-join.toml` (`PROMO_SCENARIO=... cargo test --locked --features shots --lib promo::runner::film -- --ignored --exact`). Expected: ok, so `Start::Connected` still works through the new `Connect` path.
- [ ] **Step 5: Commit:** `git commit -m "Answer each Connect with a session of its own, and a Files Test as the backend does"`.

### Task 10: Answer the folder pick and the source read

**Files:**
- Modify: `src/promo/scenario.rs`: a `pick` step
- Modify: `src/promo/runner.rs`: `play()` and `pump()`

- [ ] **Step 1: Write the failing scenario test** in `scenario.rs`:

```rust
#[test]
fn a_pick_names_the_button_whose_picker_it_answers() {
    let scenario = parse(
        "database = \"bookshop-exports\"\nstart = \"connections\"\n[[scene]]\nsteps = [{ pick = \"Choose a folder\" }]\n",
    )
    .unwrap();
    let Scene::Shot { steps, .. } = &scenario.scenes[0] else { panic!() };
    assert_eq!(steps[0], Step::Pick("Choose a folder".into()));
    let error = parse("[[scene]]\nsteps = [{ pick = \"Choose a folder\" }]\n").unwrap_err();
    assert_eq!(error, "a pick answers with the Bookshop's exports: database = \"bookshop-exports\"");
}
```

- [ ] **Step 2:** Run `~/.cargo/bin/cargo test --lib promo::scenario`. Expected: FAIL.
- [ ] **Step 3: Implement**
- Add `Step::Pick(String)`: click the label, then answer the dialog's `pick_request` with the exports folder. Read the request as `partial_test_tests.rs:41` does, through the dialog's `ConnectionForm`:

```rust
fn pick(&mut self, label: &str) {
    self.click(label);
    let request = self
        .form()
        .pick_request
        .unwrap_or_else(|| panic!("{}: {label:?} asked for no folder", self.at));
    self.harness.app.apply(Action::Backend(Event::FilePicked {
        request,
        path: Some(self.exports.clone()),
    }));
    self.must_take();
}
```

- `self.exports` is the folder `database()` wrote, kept on `Film`.
- `self.form()` returns the `ConnectionForm` in `harness.app.dialog`; copy the `form()` helper from `src/ui/partial_test_tests.rs`.
- In `Film::pump`, after `live.pump`, answer each new `harness.app.backend.sources_read` entry, counted like `Live::answered`:

```rust
while let Some(source) = self.harness.app.backend.sources_read.get(self.sources_answered).cloned() {
    self.sources_answered += 1;
    if let FilesFound::Reading(request) = self.form().files_found {
        let reading = self.form().reading();
        let result = tabletist_db::files::scan_past(&source, |file| reading.skips(file), false)
            .map_err(|error| error.to_string());
        self.harness.app.apply(Action::Backend(Event::SourceRead { request, result }));
    }
}
```

`self.form().reading()` stands for whatever the form calls its `Reading`. Find the name in `app.rs` `read_form_source`, which passes it to `backend.read_source`.

- [ ] **Step 4:** Run `~/.cargo/bin/cargo test --features shots --lib promo`. Expected: PASS.
- [ ] **Step 5: Commit:** `git commit -m "Answer a promo video's folder pick with the Bookshop's exports, and read it"`.

### Task 11: A `scroll` step

**Files:**
- Modify: `src/promo/scenario.rs`: `Step::Scroll(String)`
- Modify: `src/promo/runner.rs`

- [ ] **Step 1: Spike.** In a throwaway test, open the Files dialog in the 1200x750 shots harness, find the node named `"Join with saved connections, None attached, optional"` and request accesskit `Action::ScrollIntoView` on it through the harness. Settle twice (memory: egui scroll lands frames later), then check that its rect is inside the dialog's clip rect.
  - If ScrollIntoView doesn't move it, use a mouse wheel over the dialog's fields until the node's rect is inside the clip rect instead: an `egui::Event::MouseWheel` at the dialog's centre, as many times as needed.
  - Delete the spike when done.
- [ ] **Step 2: Write the failing scenario test** for `{ scroll = "Join with saved connections, None attached, optional" }` parsing to `Step::Scroll`. It has the same shape as Task 10's test, without the database rule.
- [ ] **Step 3: Implement** `fn scroll(&mut self, label: &str)` with the method the spike proved. Take frames while the view moves, so the scroll is filmed, not cut. Then `must_take()`. A label that is already in view changes nothing; that is an error, as for any other step.
- [ ] **Step 4:** Run `~/.cargo/bin/cargo test --features shots --lib promo`. Expected: PASS.
- [ ] **Step 5: Commit:** `git commit -m "Scroll a promo video's view to what a step names"`.

### Task 12: A CSV of the promo's own that fails its check

**Files:** Modify `src/promo/runner.rs` (`clear_exports`, `database()`) and its tests.

- [ ] **Step 1: Write the failing test** (`runner.rs` `mod tests`):

```rust
#[test]
fn the_shipments_read_their_first_rows_and_fail_past_them() {
    let dir = tempfile::tempdir().unwrap();
    write_shipments(dir.path()).unwrap();
    let text = std::fs::read_to_string(dir.path().join("shipments.csv")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "order_id,shipped_on,carrier");
    assert_eq!(lines.len(), 30_002);
    assert_eq!(lines[30_001], "30001,N/A,lost in the post");
}

#[test]
fn an_earlier_runs_shipments_are_removed_too() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("bookshop-exports");
    clear_exports(&folder).unwrap();
    write_bookshop_files(&folder).unwrap();
    write_shipments(&folder).unwrap();
    clear_exports(&folder).unwrap();
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}
```

- [ ] **Step 2:** Run `~/.cargo/bin/cargo test --features shots --lib promo::runner`. Expected: FAIL (compile).
- [ ] **Step 3: Implement**

```rust
/// The promo's own export, not the fixture's: 30,000 shipments a Test
/// reads as dated, then one whose date is `N/A`, which only the check in
/// full finds. One click reads its column as text.
const SHIPMENTS: &str = "shipments.csv";

pub(super) fn write_shipments(folder: &Path) -> std::io::Result<()> {
    let carriers = ["Royal Mail", "DHL", "UPS", "La Poste"];
    let mut text = String::from("order_id,shipped_on,carrier\n");
    for id in 1..=30_000u32 {
        let day = (id % 28) + 1;
        let month = (id % 12) + 1;
        text.push_str(&format!("{id},2026-{month:02}-{day:02},{}\n", carriers[id as usize % 4]));
    }
    text.push_str("30001,N/A,lost in the post\n");
    std::fs::write(folder.join(SHIPMENTS), text)
}
```

- `clear_exports` treats `SHIPMENTS` as one of its own, next to `BOOKSHOP_FILES`.
- `database()` writes it with the exports only when `scenario.start == Start::Connections`. The old scenarios keep their 7 files.
- [ ] **Step 4:** Run `~/.cargo/bin/cargo test --features shots --lib promo`. Expected: PASS.
- [ ] **Step 5: Commit:** `git commit -m "Give the promo's exports a CSV that fails past its first rows"`.

### Task 13: Ship Run 2

- [ ] Run fmt, clippy, the promo tests and `cargo test --test engines`. Clear the PostgreSQL `bookshop` (55432) first. Run the `tabletist-db` Files tests too.
- [ ] Update `contrib/promo/README.md`: `start`, `[[saved]]`, `pick`, `scroll`, and the promo's `shipments.csv`.
- [ ] Ask Igor before pushing and opening the PR.

---

# Run 3: the scenarios, filmed

### Task 14: `files-join.toml` (macOS)

**Files:** Rewrite `contrib/promo/scenarios/files-join.toml`.

```toml
# Tabletist 0.8's Files connection, explained: a folder of exports made a
# connection, the saved PostgreSQL Bookshop attached, a CSV that won't
# read mended, and one query joining a CSV to live Postgres rows. The
# words are read, not heard (speak = false), over the calm bed.
#
#   psql postgres://tabletist:tabletist@localhost:55432/bookshop \
#     -f crates/tabletist-db/fixtures/bookshop/postgres.sql
#   CHROME=/usr/bin/chromium contrib/promo/make contrib/promo/scenarios/files-join.toml --final
title = "Tabletist 0.8"
database = "bookshop-exports"
start = "connections"
speak = false
music = "calm"
tempo = 96

[[saved]]
connection = "Bookshop"
environment = "dev"
url = "postgres://tabletist:tabletist@localhost:55432/bookshop?sslmode=disable"

[intro]
title = "Join a CSV to Postgres"
text = "Tabletist 0.8"

[[scene]]
say = "A folder of exports opens as a database."
steps = [
  { click = "New connection" },
  { click = "Files" },
  { hold = 0.4 },
]

[[scene]]
say = "Pick the folder: every CSV, Parquet and JSON file in it is a table."
steps = [
  { pick = "Choose a folder" },
  { hold = 1.2 },
]

[[scene]]
say = "Attach a saved Postgres connection, and name its schema."
steps = [
  { scroll = "Join with saved connections, None attached, optional" },
  { click = "Join with saved connections, None attached, optional" },
  { click = "Attach Bookshop dev" },
  { click = "bookshop" },
  { command = "select_all" },
  { type = "bookshop_development" },
  { hold = 0.6 },
]

[[scene]]
say = "Test reads every file to its end, and says which one won't read, and why."
steps = [
  { click = "Test" },
  { hold = 1.6 },
]

[[scene]]
say = "One click reads that column as text, and the file reads."
steps = [
  { click = "Read shipped_on as text" },
  { hold = 1.2 },
]

[[scene]]
say = "Your files are tables, and Postgres is a schema, with its Dev badge."
steps = [
  { click = "Save & Connect" },
  { hold = 0.6 },
  { click = "Schema" },
  { hold = 1.2 },
  { press = "esc" },
]

[[scene]]
say = "One query joins a CSV to live Postgres rows. Everything stays read-only."
steps = [
  { command = "new_sql_tab" },
  { type = "SELECT r.order_id, r.reason, o.email, o.total\n  FROM returns r\nJOIN bookshop_development.orders o ON o.id = r.order_id" },
  { press = "esc" },
  { command = "run_statement" },
  { hold = 0.3 },
  { click = "97.20" },
  { hold = 2.0 },
]

[outro]
```

Notes for the implementer:
- `select_all` stands for the keymap command for cmd+A in a text field. Look up its real name in `crates/tabletist-core/src/keymap.rs`, or use `{ press = "cmd+a" }`.
- If `"Files"` is ambiguous on the first click, the runner says which nodes match. Use the label it names for the Type row.
- The attachment field's accesskit value is `"bookshop"`. If `click` doesn't find it by value, focus it with `{ press = "tab" }` from the ticked row.
- Without `beats` the video is narrated, not a reel, so the camera stays at 1.25 and each scene lasts while its line is read.

- [ ] **Step 1:** Write the file.
- [ ] **Step 2:** Seed PostgreSQL (the header's `psql` line), then film the frames only: `CHROME=/usr/bin/chromium contrib/promo/make contrib/promo/scenarios/files-join.toml --frames-only`. Fix each step the runner stops at, following its message.
- [ ] **Step 3:** Render stills, at least one per scene, and look at them:

```bash
CHROME=/usr/bin/chromium contrib/promo/make contrib/promo/scenarios/files-join.toml --reuse --still 2 6 10 14 18 22 28 34
```

Check on the stills:
- the subtitles read at their new size;
- the banner names `shipments.csv`;
- the badge shows;
- the join's 4 rows show;
- nothing but Bookshop data appears.

- [ ] **Step 4:** Commit: `git commit -m "Film the Files connection made, attached, mended and joined"`.

### Task 15: `files-join-omarchy.toml`

- [ ] **Step 1:** Write it from Task 14's file with `look = "omarchy"` and these changes:
  - Labels are lowercase: `"new connection"` (or `{ command = "new_connection" }`), `"files"`, `"test"`, `"read shipped_on as text"` (or `{ press = "t" }`).
  - The folder is typed, not picked: `{ press = "tab" }` until the folder field has focus, `{ type = "/tmp/bookshop-exports" }`, then `{ press = "tab" }` to leave it, which reads the source. The runner answers that read (Task 10).
  - In the Join scene the row reads `[x] DEV Bookshop · db as <field>`. Click `"Attach Bookshop dev"` (same accessible name) and type the name the same way.
  - Save & Connect is `{ command = "form_save_and_connect" }`.
  - The query scene presses `esc` to normal mode before `run_statement`, as the current Omarchy scenario does.
- [ ] **Step 2:** Film, take stills, look (as Task 14).
- [ ] **Step 3:** Commit.

### Task 16: Final cuts

- [ ] Render both with `--final`. Check their length with ffprobe; expect 45 to 70 s.
- [ ] Look through one still every 3 s for each cut.
- [ ] Copy them to `~/Videos/tabletist/`, replacing the old ones once Igor has watched them.
- [ ] The videos are never committed or pushed. Ask Igor before pushing the scenarios and opening the PR.
