# Ask as a chat, trial step 3: what you asked stays in the script

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Each answer the assistant puts in the script comes with the request that brought it, as a `-- ✦ request` comment line above the block. The line is drawn as a chat row and is kept, deleted and undone like any other SQL.

**Architecture:**
- `put_block` (src/app/ask.rs) writes the ✦ line between the gap it puts before the block and the block. The line is in `Suggestion.added` but not in `Suggestion.range`. So Discard takes it out with the block, Accept and run runs the block alone, and the card's gap stays under the block.
- A refine keeps the ✦ lines that were above the block it replaces and writes its own under them. A request repeated unchanged is not written twice.
- Ask's key on a ✦ line opens the field with that line's request already in it.
- The editor colours a ✦ comment: `--` faint, `✦` in the accent, the request dim. On macOS a faint accent wash lies behind each ✦ line, and an accent bar stands beside it in both looks.

**Tech Stack:** Rust, egui 0.38 (the crmne fork), `tabletist_db::sql` tokens and statements.

**Decisions (Igor, 2026-12-15):**
- Option A on the canvas ("Keeping what you asked", boards MacKeepAsks and OmarchyKeepAsks): asks are part of the script.
- The assistant's "what it does" sentence stays on the card only. Only the request is written into the script.

**Departures from the boards, each up for a yes before code:**
1. `--` stays visible, drawn faint: the caret walks over what is drawn, so nothing is hidden. The request is in the editor's monospace face, not in the sans face the macOS board shows.
2. A refine keeps the earlier ✦ lines over its own, so a statement refined twice reads as a short thread. An unchanged repeat is skipped.
3. Ask's key on a ✦ line starts the field from that request. The answer lands under the statement as a new block, as any ask's does. It does not take the statement's place: rewriting a statement you accepted in place is not built.
4. The request goes into the script with the block, when the answer arrives, not when the block is accepted. Discard takes both out. A block typed over keeps its line.
5. On Omarchy the ✦ bar stands where the Run bar does, in the same accent. The ✦ and the dim request tell the two apart.

**Rules (as in steps 1 and 2):**
- Use `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`.
- No design checks in tests. Throwaway screenshot scenes are never committed.
- No attribution lines in commits. Commits are signed; if 1Password is locked, stage and say so.
- The request text is never logged or Debug-printed. `Suggestion`'s hand-written Debug already prints lengths only.

---

## Files

- Modify `src/app/ask.rs`:
  - new `ASKED`, `asked_line`, `asked_in`;
  - `take_block_out` returns the earlier ✦ lines;
  - `put_block` writes the ✦ lines;
  - `asked` passes the earlier lines through;
  - `open_ask` starts from a ✦ line;
  - tests.
- Modify `src/ui/sql_text.rs`:
  - `runs` colours a ✦ comment;
  - new `asked_lines`;
  - `Lines.asks`;
  - `draw_lines` paints the wash and bar;
  - tests.
- Modify `src/ui/ask_tests.rs`: expected scripts gain the ✦ line.
- Modify `docs/src/content/docs/sql-editor.md`: the Ask and Refine paragraphs.

---

### Task 1: The request is written above its block

**Files:** `src/app/ask.rs`, `src/ui/ask_tests.rs`

- [ ] **Step 1: Write the failing tests** (in `src/app/ask.rs`'s `mod tests`, next to `a_refine_of_a_block_between_statements_puts_its_answer_in_the_blocks_place`)

```rust
    #[test]
    fn an_answer_is_put_under_its_request_and_discard_takes_both_out() {
        let (mut harness, tab, id) = editor();
        suggested_at(&mut harness, (tab, id), ("select 1;\nselect 3;", 0), "select 2;");
        let editor = sql(&harness, tab, id);
        assert_eq!(editor.text, "select 1;\n\n-- ✦ the second one\nselect 2;\nselect 3;");
        // The block is the statement alone: the request is above it.
        let range = editor.suggested().unwrap().range.clone();
        assert_eq!(&editor.text[range], "select 2;");
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, "select 1;\nselect 3;");
    }

    #[test]
    fn a_refine_writes_its_request_under_the_earlier_one() {
        let (mut harness, tab, id) = editor();
        suggested_at(&mut harness, (tab, id), ("select 1;\nselect 3;", 0), "select 2;");
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        sql_mut(&mut harness, tab, id).ask.as_mut().unwrap().line = "only even ones".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(&mut harness, (session, request), Ok(answer("select 2, 2;", false)));
        assert_eq!(
            sql(&harness, tab, id).text,
            "select 1;\n\n-- ✦ the second one\n-- ✦ only even ones\nselect 2, 2;\nselect 3;"
        );
        // Discard takes the whole thread out with the block.
        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
        assert_eq!(sql(&harness, tab, id).text, "select 1;\nselect 3;");
    }

    #[test]
    fn a_refine_sent_unchanged_does_not_write_its_request_twice() {
        let (mut harness, tab, id) = editor();
        suggested_at(&mut harness, (tab, id), ("select 1;", 0), "select 2;");
        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(&mut harness, (session, request), Ok(answer("select 22;", false)));
        assert_eq!(sql(&harness, tab, id).text, "select 1;\n\n-- ✦ the second one\nselect 22;");
    }

    #[test]
    fn a_request_on_several_lines_is_written_on_one() {
        assert_eq!(super::asked_line("a\nb\r\n c"), "-- ✦ a b  c");
        assert_eq!(super::asked_in("  -- ✦ images per kind"), Some("images per kind"));
        assert_eq!(super::asked_in("-- images"), None);
    }
```

- [ ] **Step 2: Run them and see them fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib -- app::ask::tests::an_answer_is_put_under app::ask::tests::a_refine_writes app::ask::tests::a_refine_sent_unchanged app::ask::tests::a_request_on_several`

Expected: compile errors for `asked_line` and `asked_in`.

- [ ] **Step 3: Add the line's helpers** (in `src/app/ask.rs`, above `fn put_block`)

```rust
/// What starts a request's line in the script: a comment in every
/// dialect the assistant writes for (MySQL needs the space after `--`).
pub(crate) const ASKED: &str = "-- ✦ ";

/// The script's line for `request`: on one line, whatever it was typed on.
pub(crate) fn asked_line(request: &str) -> String {
    let flat: String = request
        .chars()
        .filter(|c| *c != '\r')
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    format!("{ASKED}{}", flat.trim())
}

/// The request a script's `line` holds, where it is a request's line.
pub(crate) fn asked_in(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix(ASKED.trim_end()).map(str::trim)
}
```

- [ ] **Step 4: `take_block_out` hands back the earlier ✦ lines**

Its return type becomes `Option<(usize, String, Vec<String>)>`. The gap it returns has the ✦ lines taken out; the third value is those lines, in order:

```rust
    let gap = sql
        .text
        .get(suggestion.added.start..suggestion.range.start)?;
    // The requests above the block go back over the answer that replaces
    // it; the rest of what went before it is put before it again.
    let mut earlier = Vec::new();
    let mut rest = String::new();
    for line in gap.split_inclusive('\n') {
        match asked_in(line) {
            Some(_) => earlier.push(line.trim_end().to_owned()),
            None => rest.push_str(line),
        }
    }
    let gap = rest;
```

In `asked`, `replaced` now carries the three values:
- match `Some((byte, _, _))` and `Some((byte, gap, _))` where it matched pairs;
- keep `earlier` beside `lands` (`let earlier = replaced.as_ref().map(|(_, _, e)| e.clone()).unwrap_or_default();` before the `match replaced`);
- return it in the tuple: `Some((conn, sql, shown, lands, earlier))`.

Pass it to `put_block` where that tuple is used (search for `put_block(`).

- [ ] **Step 5: `put_block` writes the lines**

Change the signature to `fn put_block(sql: &mut SqlTab, answered: AskAnswered, shown: bool, lands: Lands, earlier: Vec<String>)`. Take the request before the text is changed (move the `sql.ask.take()` up to the top), and build the lines:

```rust
    let (asked, tables) = sql
        .ask
        .take()
        .map(|ask| (ask.line, ask.added))
        .unwrap_or_default();
    // The requests over the block: a refine's earlier ones, then its own,
    // unless it is the last one again.
    let mut thread = earlier;
    let own = asked_line(&asked);
    if thread.last() != Some(&own) {
        thread.push(own);
    }
    let thread: String = thread.iter().map(|line| format!("{line}\n")).collect();
```

In `Lands::Under`, push `thread` after `gap`:

```rust
            sql.text.push_str(gap);
            sql.text.push_str(&thread);
            let start = sql.text.len();
```

In `Lands::At`, put it in the block and count it as the gap's:

```rust
            let block = format!("{gap}{thread}{written}{close}");
            sql.text.insert_str(byte, &block);
            let end = match close {
                "\n" => byte + block.len() - 1,
                _ => byte + block.len(),
            };
            (byte, byte + gap.len() + thread.len(), end, byte + block.len())
```

Remove the later `let (asked, tables) = …` that the top one replaces. Update the doc comment: "Over the block go the requests that brought it (`ASKED` lines): a refine's earlier ones, then its own."

- [ ] **Step 6: Run the new tests and see them pass**

Run the command from Step 2. Expected: 4 passed.

- [ ] **Step 7: Update the expected scripts the line changes**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib -- ask sql_text sql_editor 2>&1 | grep -E "^    [a-z_:]+$"`

Each failing test asserts a script with an answer in it. In each expected script, put `-- ✦ <the request that test sent>\n` right before the block. In `src/app/ask.rs` the request is `"the second one"` for `suggested`/`suggested_at`, and the line the test passed to `ask(…)` elsewhere. Do not change what a test checks, only the expected text. A test that compares `suggestion.range` with the text after the gap needs no change, because the range is the block alone.

Then run the same command again. Expected: no failures.

- [ ] **Step 8: Commit**

```bash
git add src/app/ask.rs src/ui/ask_tests.rs
git commit -m "Write the request above the block it brought, and a refine's under the earlier ones"
```

### Task 2: Ask's key on a ✦ line starts from its request

**Files:** `src/app/ask.rs`

- [ ] **Step 1: Write the failing test**

```rust
    #[test]
    fn ask_on_a_request_s_line_starts_from_that_request() {
        let (mut harness, tab, id) = editor();
        let editor = sql_mut(&mut harness, tab, id);
        editor.text = "-- ✦ images per kind\nselect 1;\n\nselect 2;".into();
        editor.cursor = 3;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        let editor = sql(&harness, tab, id);
        let ask = editor.ask.as_ref().unwrap();
        assert_eq!(ask.line, "images per kind");
        assert!(!ask.refines);
        // Its answer lands under the statement the line is over.
        let dialect = Some(tabletist_db::Dialect::Sqlite);
        assert_eq!(super::field_line(dialect, editor), Some(2));
    }
```

- [ ] **Step 2: Run it and see it fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib -- app::ask::tests::ask_on_a_request_s_line`

Expected: FAIL, `left: ""`.

- [ ] **Step 3: Start the field from the line** (in `open_ask`, the `None` arm, after `let (line, added) = refined.unwrap_or_default();`)

```rust
                // On a request's line: that request again.
                let line = match refines {
                    true => line,
                    false => {
                        let start = sql.text[..sql.cursor.min(sql.text.len())]
                            .rfind('\n')
                            .map_or(0, |n| n + 1);
                        let end = sql.text[start..].find('\n').map_or(sql.text.len(), |n| start + n);
                        asked_in(&sql.text[start..end]).map_or(line, str::to_owned)
                    }
                };
```

Add to `open_ask`'s doc: "On a request's line (`ASKED`) it starts with that request."

- [ ] **Step 4: Run it and see it pass**

Expected: 1 passed. If `field_line` gives 1, the comment is not part of the statement under it: report this rather than changing `statement_at`.

- [ ] **Step 5: Commit**

```bash
git add src/app/ask.rs
git commit -m "Start Ask from the request on the cursor's line"
```

### Task 3: A ✦ line is drawn as a chat row

**Files:** `src/ui/sql_text.rs`

- [ ] **Step 1: Write the failing tests** (in `sql_text.rs`'s tests, beside the `color_of` test)

```rust
    #[test]
    fn a_request_s_line_is_faint_marked_and_dim() {
        let palette = Palette::light();
        let text = "-- ✦ images\nselect 1; -- ✦ not at a line's start? still one";
        let tokens = sql::tokenize(Dialect::Sqlite, text);
        let runs = runs(&tokens, text, &palette);
        let colour = |part: &str| {
            let at = text.find(part).unwrap();
            runs.iter().find(|(range, _)| range.contains(&at)).unwrap().1
        };
        assert_eq!(colour("--"), palette.faint);
        assert_eq!(colour("✦"), palette.accent);
        assert_eq!(colour("images"), palette.dim);
        assert_eq!(asked_lines(&tokens, text), vec![1]);
    }
```

`asked_lines` lists the lines (from 1) whose first code is a ✦ comment. A ✦ comment after a statement on its line is coloured like one, but it is not a request's line.

- [ ] **Step 2: Run it and see it fail**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib -- ui::sql_text::tests::a_request_s_line`

Expected: compile error for `asked_lines`.

- [ ] **Step 3: Colour the comment** (in `runs`, replacing the token loop's body)

```rust
    for token in tokens {
        // The tokens cover the text; were one missing, its text is plain.
        push(at..token.range.start, palette.text);
        at = token.range.end;
        let said = &text[token.range.clone()];
        match token.kind == TokenKind::Comment && said.starts_with(crate::app::ask::ASKED) {
            // A request's line: the `--` faint, the mark in the accent,
            // the request dim.
            true => {
                let mark = token.range.start + "-- ".len();
                let after = mark + '✦'.len_utf8();
                push(token.range.start..mark, palette.faint);
                push(mark..after, palette.accent);
                push(after..token.range.end, palette.dim);
            }
            false => push(token.range.clone(), color_of(token.kind, palette)),
        }
    }
```

(`crate::app::ask` is reachable from the UI already: `sql_text` calls `crate::app::ask::field_line`.)

- [ ] **Step 4: List the lines**

```rust
/// The lines (from 1) of `text` that are a request's line: their first
/// code is a `-- ✦` comment.
fn asked_lines(tokens: &[Token], text: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    let mut line = 1;
    let mut first = true;
    for token in tokens {
        if token.kind == TokenKind::Whitespace {
            let breaks = text[token.range.clone()].matches('\n').count();
            if breaks > 0 {
                line += breaks;
                first = true;
            }
            continue;
        }
        let said = &text[token.range.clone()];
        if first && token.kind == TokenKind::Comment && said.starts_with(crate::app::ask::ASKED) {
            lines.push(line);
        }
        first = false;
        // A `--` comment runs to its line's end; any break in another
        // token (a string, a block comment) moves the line on.
        line += said.matches('\n').count();
    }
    lines
}
```

Keep it in `Parsed` (`asks: Vec<usize>`, filled in `parsed` from the same tokens), so a frame that changes nothing works nothing out again.

- [ ] **Step 5: Paint the wash and the bar**
  - Add `asks: &'a [usize]` to `Lines`. The editor's `Lines` gets `&parsed.asks`; the preview's gets `&[]`.
  - In `draw_lines`, after the block's wash and before `ui.painter().set(…)`:

```rust
    // A request's line: on macOS a faint wash of the accent behind it,
    // the gutter left out; in both looks the accent's bar beside it.
    for &line in lines.asks {
        let Some(y) = edited.span(lines.starts, &(line..=line)) else {
            continue;
        };
        if !look.terminal {
            let text = egui::Rangef::new(bar.max, pane.right());
            behind.push(fill(across(text, y), palette.accent_faint));
        }
        behind.push(fill(across(bar, y), palette.accent));
    }
```

  - Move the `let bar = …` line above this loop if it is defined after it.

- [ ] **Step 6: Run the tests**

Run: `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --lib -- ask sql_text sql_gaps sql_editor`

Expected: all pass.

- [ ] **Step 7: Look at it, then throw the scene away**
  - Add a throwaway scene to `src/shots.rs` (`--features shots`) with the Bookshop script `-- ✦ images per kind and year\nselect kind, count(*) from book_images group by 1;`, in macOS light and dark and in Omarchy.
  - Render it and compare it with the MacKeepAsks and OmarchyKeepAsks boards by eye.
  - Then `git checkout src/shots.rs` and delete the PNGs. Never commit them.

- [ ] **Step 8: Commit**

```bash
git add src/ui/sql_text.rs src/app/ask.rs
git commit -m "Draw a request's line as a chat row: the mark in the accent, the request dim, a bar beside it"
```

### Task 4: Docs and checks

**Files:** `docs/src/content/docs/sql-editor.md`

- [ ] **Step 1: Say it in the Ask section** (after the paragraph that says where the answer is written, line ~198)

> The block comes with your request above it, as a comment: `-- ✦ ` and what you asked. It stays when you accept the block and goes when you discard it. It is part of the script: it is saved with it, deleted and undone like any other line, and sent with the script, to the assistant too. Ask's key on such a line opens Ask with that request in it.

- [ ] **Step 2: Say it in Refine** (line ~262): "Your new request goes under the earlier one, so the block keeps the thread of what you asked."

- [ ] **Step 3: Run the checks**

```bash
CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo fmt --all --check
CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
CARGO_TARGET_DIR=$PWD/target RUSTDOCFLAGS="-D warnings" ~/.cargo/bin/cargo doc --workspace --no-deps
CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo test --workspace --no-fail-fast
(cd docs && npm run check)
```

Expected: all clean. The Redis probe test fails here because the local server is Valkey; that one is known.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs/sql-editor.md
git commit -m "Say in the docs that a request stays above its block"
```

---

## As built

- Tasks 1 to 4 landed as planned, a commit each. Task 1 changed 48 existing tests' expected scripts to hold the ✦ line; none changed what it checks.
- **Added: the ✦ glyph is bundled.** No face of any look has U+2726, and egui's own fonts don't either, so it drew as a box. `assets/fonts/NotoSansSymbols2-Mark.ttf` is Noto Sans Symbols 2 cut to ✦ alone (`pyftsubset --unicodes=U+2726 --layout-features= --no-hinting --desubroutinize`). `fonts::configure` puts it last behind every family, on every platform, Windows included, and About credits it there too. A test checks that every look draws ✦.
- **Review fixes:**
  - `open_ask` floors the cursor to a character boundary before it reads the cursor's line.
  - `asked_in` takes the whole `ASKED`, as the editor's marking does.
  - The About notices test runs on Windows too.
- **Left as it was:** `style::set_read_faces` calls `configure` again and re-applies the rendering tweak only to the terminal and installed families. So after it, ✦ (like "keys") is drawn without that tweak. This is older than this change.
- **Behaviour to know:**
  - The ✦ line is part of the statement under it, so Run, Explain and Accept and run on a typed-over block send it to the database as a comment.
  - Backspace at the block's first column joins the block into the comment line, as it would with any comment.
