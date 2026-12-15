# Ask as a chat, trial step 2: the Ask field in the gap — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Ask field opens in a gap under the last line of the statement the cursor is in, where its answer will land, in both looks: on macOS in place of the band over the script, on Omarchy in place of the `ask>` line at the pane's foot.

**Architecture:** The place an answer lands (`Ask.lands`) is set when the field opens, not when it sends. A new `app::ask::field_line` says which line the field's gap opens under: the line of that place as the script is now (`landed_at`), or the suggested block's last line for a field that refines it. `sql_text` opens one gap, either the field's or (no field open) step 1's card's, through the same `sql_gaps::open` and remembered-height pattern, and draws the field in it: on macOS `ask::field` (today's `band`, drawn into a place it is given), on Omarchy `ask::terminal_field` (the `ask>` line, with what stands over it today drawn under it). `sql_editor` stops calling `band`; `terminal_rows` draws only for a waiting block with no field open.

**Tech Stack:** Rust 1.98, egui 0.38 (crmne fork, rev f10a393), `tabletist_db::sql`.

**Spec:** none yet; step 2 of the code trial before run 1d enters the spec. Spec edits wait until the trial is judged.

**Boards:** `MacFieldInGap`, `MacFieldInGapDark` and `OmarchyFieldInGap` on the prototype canvas (https://claude.ai/artifact/4DsaEpNCBjXdggW8nPTR4q). Igor approved them and their three departures on 2026-12-15.

---

## Before you start

- `$C` means `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`. Never build in `/tmp`.
- zsh: never name a variable `path`; chain commit steps with `&&`.
- Commits are signed through 1Password; "agent refused operation" means it is locked: stage, say so, wait. No attribution lines.
- The checks: `$C fmt --all --check`, `$C clippy --locked --workspace --all-targets -- -D warnings`, `$C test --locked --workspace --all-targets --no-fail-fast` (the Redis probe test fails here on Valkey; known), `RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps`, then `cd docs && npm run check`.
- No test calls the real provider. No design or pixel checks. Screenshots stay local, Bookshop demo data only. The script, request text and payload are never logged or `Debug`-printed.
- Views do not mutate app state except a control's own value, a reported cursor, or a one-time flag.
- 2a's question (`AskPhase::Choosing`) moves with the field and keeps its keys: ↑/↓ or j/k, Enter, a click picks at once, Esc drops the question. Its tests in `src/ui/ask_tests.rs` must keep passing.

## Departures (approved 2026-12-15)

1. **The place is set when the field opens.** The answer lands under the statement the cursor was in when the field opened, moved by later edits as step 1 moves it; not the cursor's statement at Enter. A field that refines a block keeps step 1's rule (its answer replaces the block).
2. **macOS: the band over the script goes.** The field, its Context line and what it says (failed, no statement, not set up, 2a's question) stand in a gap under the statement's last line, at the text's left edge, and scroll with the script. The field is brought into view when it opens.
3. **Omarchy: the `ask>` line moves into the gap.** What it says (failed, the question, what is sent, the not-set-up words, "+ table"'s list) stands under it in the gap. With no field open and a block waiting, the pane's last rows stay as step 1 has them.

Choices made here (in the PR for a yes):

4. While a field refines its block, its gap opens under the block's last line, and the card's does not (the card is not drawn while a field is open, as today).
5. One gap per editor at a time: the field's, else the card's.
6. The field's gap height is remembered per editor, under its own id, and the frame is drawn again when it differs, as for the card.

## File structure

| File | What changes |
|---|---|
| `crates/tabletist-core/src/model.rs` | `Ask.lands` doc: set when the field opens |
| `src/app/ask.rs` | `statement_end` helper; `open_ask` sets `lands`; `send_ask` keeps it; `field_line` |
| `src/ui/sql_editor.rs` | no `band` call; `terminal_rows` only for a waiting block; `context` passed to `sql_text::show` |
| `src/ui/sql_text.rs` | `show` takes `context`; one gap, the field's or the card's; the field drawn in it |
| `src/ui/ask.rs` | `band` becomes `field` (drawn at a place in the gap); `terminal_field` (the `ask>` line and what it says, downward) |
| `src/ui/ask_tests.rs` | tests move from the band and the pane foot to the gap |
| `docs/src/content/docs/sql-editor.md` | where the field opens |

---

### Task 1: The place is set when the field opens

**Files:** `src/app/ask.rs`, `crates/tabletist-core/src/model.rs`

- [ ] **Step 1: Write the failing test** (in `src/app/ask.rs`'s tests, after `an_answer_lands_where_the_edits_made_while_it_was_out_moved_its_statement`):

```rust
    #[test]
    fn an_answer_lands_under_the_statement_the_field_opened_at() {
        let (mut harness, tab, id) = editor();
        let typed = sql_mut(&mut harness, tab, id);
        typed.text = "select 1;\nselect 3;".into();
        typed.cursor = 0;
        harness.app.apply(Action::AskAi { tab, sql_tab: id });
        // The caret goes to the second statement before Enter.
        let moved = sql_mut(&mut harness, tab, id);
        moved.cursor = moved.text.len();
        moved.ask.as_mut().unwrap().line = "the second one".into();
        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
        let (session, request, _) = *asks(&harness).last().unwrap();
        answered(&mut harness, (session, request), Ok(answer("select 2;", false)));
        assert_eq!(sql(&harness, tab, id).text, "select 1;\n\nselect 2;\nselect 3;");
    }
```

- [ ] **Step 2: Run it, expect FAIL** (the block lands under the script): `$C test --lib -- an_answer_lands_under_the_statement_the_field_opened_at`

- [ ] **Step 3: Implement.** Add, near `landing`:

```rust
/// The end of the statement `cursor` is in, in `text` (`statement_at`):
/// an edit before it moves it, wherever in the statement the cursor was.
/// The cursor itself where the script has no statement.
fn statement_end(dialect: Option<tabletist_db::Dialect>, text: &str, cursor: usize) -> usize {
    let statements = dialect
        .map(|dialect| tabletist_db::sql::statements(dialect, text))
        .unwrap_or_default();
    tabletist_db::sql::statement_at(&statements, cursor).map_or(cursor, |statement| statement.end)
}
```

In `open_ask`, read the dialect before borrowing the tab (`let dialect = self.workspace(tab).and_then(|w| w.driver.dialect());`), and in the `None` arm set, for a field that does not refine:

```rust
                if !refines {
                    ask.lands = Some(Landing {
                        at: statement_end(dialect, &sql.text, sql.cursor),
                        then: sql.text.clone(),
                    });
                }
```

In `send_ask`, replace the block that computes `lands` with one that keeps a place already set and sets one only where none is (a field opened before this change cannot exist, but a refine has none and needs none):

```rust
        if let Some(sql) = self.sql_tab_mut(tab, id) {
            let lands = Landing {
                at: statement_end(dialect, &sql.text, sql.cursor),
                then: sql.text.clone(),
            };
            if let Some(ask) = sql.ask.as_mut() {
                ask.phase = AskPhase::Waiting { request, since: Instant::now() };
                ask.lands.get_or_insert(lands);
            }
        }
```

Update `Ask.lands`' doc in `model.rs`: "Where the answer goes, as the script stood when the field opened: set as it opens (as it sends, for a field that refines a block, where the answer takes the block's place)."

- [ ] **Step 4: Add `field_line`**, `pub(crate)`, next to `landed_at`:

```rust
/// The line (from 1) of `sql`'s script that its open Ask field's gap
/// opens under: the last line of the block a refining field refines,
/// else the line of the place its answer lands, as the script is now.
/// None with no field open.
pub(crate) fn field_line(dialect: Option<tabletist_db::Dialect>, sql: &SqlTab) -> Option<usize> {
    let ask = sql.ask.as_ref()?;
    let byte = match (ask.refines, sql.suggested(), ask.lands.as_ref()) {
        (true, Some(suggestion), _) => suggestion.range.end,
        (_, _, Some(lands)) => {
            let statements = dialect
                .map(|dialect| tabletist_db::sql::statements(dialect, &sql.text))
                .unwrap_or_default();
            landed_at(dialect, lands, &statements, &sql.text)
        }
        _ => statement_end(dialect, &sql.text, sql.cursor),
    };
    let byte = byte.min(sql.text.len());
    Some(sql.text[..byte].bytes().filter(|b| *b == b'\n').count() + 1)
}
```

Test it: a field opened at byte 0 of `"select 1;\nselect 3;"` has line 1; after `"select 0;\n"` is put in front, line 2; a refining field over a two-line block has the block's last line.

- [ ] **Step 5: Run `$C test --lib -- ask`, expect PASS; clippy.** Commit: "Set where an answer lands when its field opens".

### Task 2: macOS: the field in the gap

**Files:** `src/ui/ask.rs`, `src/ui/sql_text.rs`, `src/ui/sql_editor.rs`, `src/ui/ask_tests.rs`

- [ ] **Step 1: Tests first** (`src/ui/ask_tests.rs`, macOS look):
  - `the_field_opens_in_a_gap_under_the_cursors_statement`: script `"select 1;\nselect 3;"`, cursor 0, ⌘K: the field's rect (`field_id`) is under line 1's row and over line 2's row, and line 2's row moved down by at least the field's height; the toolbar's bottom and the script's first row are where they are with no field open (no band).
  - `the_field_in_the_gap_keeps_the_keyboard_and_sends`: type into it, Enter sends; Esc closes it and the gap (line 2's row back where it was).
  - The existing 2a question tests and the "what is sent"/"+ table" tests pass with the field in the gap (fix their coordinates if they read the band's place).

- [ ] **Step 2: `band` becomes `field`.** Signature:

```rust
pub(super) fn field(
    ui: &mut Ui,
    paint: Paint,
    (tab, sql): (ConnTabId, &mut SqlTab),
    (context, remembered): (Option<&Context>, Remembered<'_>),
    place: Rect,
) -> (f32, Vec<Action>)
```

It draws top-down from `place.min` across `place.width()` (no 16/12 insets, no `most` cut: the gap grows to what it draws), returns the height it drew, and draws nothing in the terminal look or with no field open. Everything else in it stays as `band` has it (keys, `line`, Context line, `not_set_up`, `question_card`, `says`, `focus::hint`).

- [ ] **Step 3: `sql_editor`:** drop the `band` call and `room.min.y += asks`; pass `context` to `sql_text::show` (new tuple member beside `dialect, remembered`).

- [ ] **Step 4: `sql_text`:** replace `card_gap` with `gap_of(ctx, sql_tab, field, dialect) -> Option<(Gap, Opened)>` where `enum Opened { Field, Card }`: the field's at `app::ask::field_line` with height from `field_height_id(field.id)` when `sql_tab.ask.is_some()` and the look is not read-only; else step 1's card gap. In `draw_text`, after `edit`, draw `ask::field` (or, in Task 3, `ask::terminal_field`) in the gap the way `suggestion_card` draws the card: the same press-in-the-gap interact, a child at `under + over` across the text column, remember `over + drawn + below` under `field_height_id`, `request_discard` when it differs, and `scroll_to_rect` when `ask.focus` is set (the frame it opens). The recompute-and-discard check after `edit` compares the gap's line and kind.

- [ ] **Step 5: Run `$C test --lib -- ask sql_text sql_gaps`; fix tests that read the band's place.** Commit: "Open the Ask field in a gap under its statement".

### Task 3: Omarchy: the `ask>` line in the gap

**Files:** `src/ui/ask.rs`, `src/ui/sql_text.rs`, `src/ui/ask_tests.rs`

- [ ] **Step 1: Tests first** (Omarchy look): `the_ask_line_opens_in_a_gap_under_the_cursors_statement` (the `ask>` line's field rect is under line 1's row and line 2's row moved down; the pane's last row is script, not `ask>`); `what_the_ask_line_says_stands_under_it` (a failed request's words are under the field's rect); the existing Omarchy 2a, "what is sent" and "+ table" tests pass.

- [ ] **Step 2: `terminal_field`:** split `terminal_rows`. With a field open it returns `(0.0, vec![])` and draws nothing at the pane's foot; with none and a block waiting it draws as today. `terminal_field(ui, paint, (tab, sql), (context, remembered), place) -> (f32, Vec<Action>)` draws, top-down from `place.min`: the `ask>` line (`ask_line`, `ASK_ROW` tall), then what stood over it (`Over`, the "+ table" list), laid downward. `over_line` and `terminal_picker` draw upward from a line's top: give them an anchor rect at `place.top() + ASK_ROW + h`, `h` being that part's height last drawn (remembered under its own id, discard on change), and room enough (`f32::INFINITY`-safe). Keys (`sent_keys`, `field_keys`) are read as in `terminal_rows`.

- [ ] **Step 3:** `sql_text` draws `terminal_field` in the field's gap across the pane less 12 at each side, as the terminal card is.

- [ ] **Step 4: Run `$C test --lib -- ask sql_text`.** Commit: "Open the ask> line in a gap under its statement".

## After the tasks

- Docs: `docs/src/content/docs/sql-editor.md` says the field opens under the statement the cursor is in, and the answer lands there.
- Throwaway screenshots in both looks (not committed) to check by eye.
- The four checks and `npm run check`; one PR, its description listing departures 1–6.

## As built

- Tasks 2 and 3 landed as one commit: with the macOS field drawn in the gap, the field's keys had to be read before the script's (`ask::field_keys_first`, called from `sql_text::draw_text` before `edit`) in both looks at once, or vim's Esc took the frame's key first.
- Task 1's commit alone does not pass clippy (`field_line` is unused until the next commit).
- The final review's fixes: the field's line is worked out again only when the script, its place or its block changed; the gaps sense clicks and drags but take no keyboard (Shift+Tab from the field went to the gap); an edit that leaves fewer lines than the gap's line draws the field under the last line; Omarchy's "+ table" list drops a stale ask for the keyboard; doc comments that still said "band" or "over the `ask>` line".
- Left as they are, in the PR for a look: a refining field whose block was typed over has no place of its own and follows the caret's statement until it sends (step 1's rule for that case); on Omarchy the gutter's press is over the left end of the `ask>` line and of the card, as step 1's card was.
