# Row delete keys, run 2: Delete row on ⌘⌫, Set NULL on ⌫

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** These looks move the keys: macOS, Windows and Linux classic.
- Delete row moves to ⌘⌫ and ⌘⌦ (Ctrl+Backspace and Ctrl+Delete on Windows and Linux classic).
- Set NULL moves to ⌫ and ⌦ (Backspace and Delete).
- ⌫ on whole rows sets nothing, and a toast names the new delete key.

The Omarchy look keeps `dd` and `x`.

**Architecture:** The keymap is the only place the keys are named. Every hint follows it:
- the shortcuts dialog;
- Settings › Keyboard;
- the row panel's footer and Restore line;
- the table footer.

`src/ui/keys.rs` reads Set NULL before Delete row, each chord with exactly its own modifiers held, so swapping the chords needs no change to the reading. The one new piece of code is the toast on whole rows. The rest is tests that press the old keys, and the docs.

**Tech Stack:** Rust, egui, GNU gettext 1.0 (`assets/i18n/update.sh`), Astro docs.

**Spec:** `docs/superpowers/specs/2026-12-08-row-delete-and-null-keys-design.md` (changes 1, 4 and 5; departure D2).

**Starts from:** run 1 merged (`2026-12-08-row-delete-keys-1-null-on-a-rectangle.md`): Set NULL and ⌘Z already act on a rectangle. Rebase on `main` first.

---

## Departures

These come from the spec, and the plan builds them as written there. Each needs a yes before Task 1:

| # | What the design says | What this run does |
| --- | --- | --- |
| D2 | MacSetTo: "⌫ NULL … on every selected cell". | On whole rows (a row number's click, ⇧Space, ⌘A), ⌫ and ⌦ set no NULL. A toast says "⌘⌫ deletes the selected rows" (Windows: "Ctrl+Backspace deletes the selected rows"). The Omarchy look gets no toast: there, whole rows come from `V`, whose keys are read elsewhere. |

## Files

- Modify `crates/tabletist-core/src/keymap.rs`:
  - the SetNull binding (~2284) and the DeleteRow binding (~2481), with its comment;
  - the test `a_chord_answers_in_the_mode_the_keymap_gives_it` (~6069);
  - a new test for the written keys.
- Modify `src/ui/keys.rs` (the grid's keys, ~2085-2140): the toast on whole rows, plus `rows_hint`.
- Modify `assets/i18n/tabletist.pot`, `assets/i18n/ru.po` and `assets/i18n/pt-BR.po`: one new message.
- Modify the tests that press the keys:
  - `src/ui/delete_tests.rs`, `src/ui/delete_many_tests.rs`, `src/ui/selection_tests.rs`, `src/ui/insert_audit_tests.rs`;
  - `src/ui/mod.rs`, `src/ui/null_block_tests.rs`.
- Modify `docs/src/content/docs/editing-data.md` and `docs/src/content/docs/keyboard-shortcuts.md`.

Build with `~/.cargo/bin/cargo`. Use the worktree's own `target/`, never `/tmp`.

---

### Task 1: The keymap

**Files:**
- Modify: `crates/tabletist-core/src/keymap.rs`

- [ ] **Step 1: Write the failing tests**

In `a_chord_answers_in_the_mode_the_keymap_gives_it` (~6085), replace:

```rust
        // The Mac sets NULL on a cell, not in its editor.
        assert_eq!(
            now(Mac, Command::SetNull, Scope::Grid, true),
            ["cmd+backspace"]
        );
        assert!(now(Mac, Command::SetNull, Scope::Grid, false).is_empty());
```

with:

```rust
        // The Mac sets NULL on a cell, not in its editor, where the keys
        // delete text.
        assert_eq!(
            now(Mac, Command::SetNull, Scope::Grid, true),
            ["backspace", "delete"]
        );
        assert!(now(Mac, Command::SetNull, Scope::Grid, false).is_empty());
        assert!(now(Mac, Command::SetNull, Scope::Inspector, false).is_empty());
        // It deletes the row with Command, on the rows and never in an
        // editor, where the chord deletes to the line's start.
        assert_eq!(
            now(Mac, Command::DeleteRow, Scope::Grid, true),
            ["cmd+backspace", "cmd+delete"]
        );
        assert!(now(Mac, Command::DeleteRow, Scope::Grid, false).is_empty());
```

Then add a test right after it:

```rust
    #[test]
    fn delete_row_is_the_command_chord_and_null_the_key_alone() {
        let keymap = Keymap::default();
        let label = |layout, command| keymap.label(layout, command).as_str().to_owned();
        assert_eq!(label(Layout::Mac, Command::DeleteRow), "⌘⌫, ⌘⌦");
        assert_eq!(label(Layout::Mac, Command::SetNull), "⌫, ⌦");
        assert_eq!(
            label(Layout::Windows, Command::DeleteRow),
            "Ctrl+Backspace, Ctrl+Delete"
        );
        assert_eq!(label(Layout::Windows, Command::SetNull), "Backspace, Delete");
        // Omarchy keeps its letters.
        assert_eq!(label(Layout::Omarchy, Command::DeleteRow), "dd");
        assert_eq!(label(Layout::Omarchy, Command::SetNull), "x");
    }
```

`Written` has `as_str` (see `format` in `src/app/keyboard_tests.rs`). The Omarchy `DeleteRow` label may also list the inspector's new-row `dd`, written once, since `label` writes each line's keys once. If it prints `dd, dd`, assert what it prints and say so in the commit.

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib -- a_chord_answers_in_the_mode delete_row_is_the_command_chord`
Expected: both FAIL. `now(Mac, SetNull, …)` is `["cmd+backspace"]`, and the Mac's DeleteRow label is `⌫, ⌦`.

- [ ] **Step 3: Move the keys**

Replace the SetNull binding (~2284):

```rust
        bind(C::SetNull, CELLS,
            // Only on a selected cell that is not being edited: in a text
            // field the chord deletes to the start of the line.
            keys(&[k("cmd+backspace")]).normal(), keys(&[k("x")])),
```

with:

```rust
        bind(C::SetNull, CELLS,
            // Only on selected cells that are not being edited: in a text
            // field the keys delete text, and clearing a field gives the
            // empty string, never NULL. As Delete clears cells in a
            // spreadsheet.
            keys(&[k("backspace"), k("delete")]).normal(), keys(&[k("x")])),
```

Replace the DeleteRow binding and its comment (~2481):

```rust
        // Backspace alone, where a connection takes Cmd+Backspace: a
        // deleted row is only marked until Save writes it, and the same key
        // brings it back, while Cmd+Backspace is Set NULL here.
        bind(
            C::DeleteRow,
            GRID,
            keys(&[k("backspace"), k("delete")]),
            keys(&[k("dd")]),
        ),
```

with:

```rust
        // Cmd+Backspace, as a connection takes it and as Finder deletes an
        // item: the key alone is Set NULL here. A deleted row is only
        // marked until Save writes it, and the same chord brings it back.
        bind(
            C::DeleteRow,
            GRID,
            keys(&[k("cmd+backspace"), k("cmd+delete")]),
            keys(&[k("dd")]),
        ),
```

- [ ] **Step 4: Run the core crate's tests**

Run: `~/.cargo/bin/cargo test -p tabletist-core`
Expected: PASS. The two tests from Step 1 now pass, and so do the conflict checks: no other command in GRID or CELLS has `backspace`, `delete`, `cmd+backspace` or `cmd+delete`. If a conflict test fails, read its message: it names the other command. Do not move that command without asking.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/keymap.rs
git commit -m "Delete a row with Cmd+Backspace and set NULL with Backspace"
```

---

### Task 2: The tests that press the keys

Moving the keys breaks every app test that presses the old ones. There are two cases:

- A press that **deletes a row** with `Modifiers::NONE` gets `Modifiers::COMMAND`.
- A press that **sets NULL** with `Modifiers::COMMAND` gets `Modifiers::NONE`.

Presses inside an open editor or a text field (typing, the completion list, close brackets), in the connection list (`DeleteConnection`), in Settings › Keyboard's recording and in the Omarchy look stay as they are. So do `COMMAND | ALT` presses (Discard).

**Files:**
- Modify: `src/ui/delete_tests.rs`, `src/ui/delete_many_tests.rs`, `src/ui/selection_tests.rs`, `src/ui/insert_audit_tests.rs`, `src/ui/mod.rs`, `src/ui/null_block_tests.rs`

- [ ] **Step 1: See what fails**

Run: `~/.cargo/bin/cargo test -p tabletist --lib 2>&1 | grep -E "^test .* FAILED|panicked" | head -60`
Expected: failures in the files below, and in no other file. A failure anywhere else is a finding: stop and look at it.

- [ ] **Step 2: Delete row presses → Command**

Change `Modifiers::NONE` to `Modifiers::COMMAND` on these presses of `Key::Backspace` or `Key::Delete`:

- `src/ui/delete_tests.rs`:
  - `backspace_marks_the_row_and_again_restores_it` (~251, 254, 256). Rename it `mod_backspace_marks_the_row_and_again_restores_it`.
  - `the_key_says_why_a_row_cannot_be_deleted` (~323).
- `src/ui/delete_tests.rs`, `backspace_in_an_open_editor_never_marks_the_row` (~297): the plain press stays, since in the editor it deletes text. After it, add the chord, which must mark nothing either:

  ```rust
          harness.press(Key::Backspace, Modifiers::COMMAND);
  ```

  Keep the asserts that follow it as they are, so they cover both presses.
- `src/ui/delete_many_tests.rs`: every `Key::Backspace` / `Key::Delete` press with `Modifiers::NONE` (16 lines). All of them delete rows. Rename `backspace_marks_the_selected_rows_and_again_restores_them` to `mod_backspace_marks_the_selected_rows_and_again_restores_them`, and fix "Backspace" to "Mod+Backspace" in the doc comments above the tests.
- `src/ui/selection_tests.rs`:
  - `delete_and_duplicate_take_every_selected_row` (~145, 148);
  - `delete_takes_the_picked_row_after_the_cursors_was_taken_out` (~342).
- `src/ui/insert_audit_tests.rs`, `undo_brings_a_dropped_row_back` (~522), `Key::Delete`.

- [ ] **Step 3: Set NULL presses → the key alone**

Change `Modifiers::COMMAND` to `Modifiers::NONE` on these presses of `Key::Backspace`:

- `src/ui/mod.rs`:
  - `set_null_says_why_where_the_column_takes_none` (~15447);
  - `mod_backspace_sets_null_and_mod_z_reverts` (~16428, ~16439). Rename it `backspace_sets_null_and_mod_z_reverts`.
  - `mod_backspace_in_an_open_editor_sets_no_null` (~17316, ~17324). Rename it `backspace_in_an_open_editor_sets_no_null`, and fix its comment "the same chord" to "the same key". In the open editor, the plain ⌫ deletes a character of the text. The test's asserts still hold: the editor is open, and nothing is pending.
  - `a_key_in_the_frame_of_a_click_is_not_the_old_cells_in_the_desktop_looks` (~17537): `let null = crate::testing::key(Key::Backspace, Modifiers::NONE);`.
  - `clearing_a_field_is_the_empty_string_and_mod_backspace_is_null` (~25370, ~25381). Rename it `clearing_a_field_is_the_empty_string_and_backspace_is_null`, and fix "Mod+Backspace" to "Backspace" in its comments. The `Modifiers::NONE` press after `Key::A, Modifiers::COMMAND` (~25388) is inside the editor. It stays.
- `src/ui/null_block_tests.rs`: `const NULL: (Key, Modifiers) = (Key::Backspace, Modifiers::NONE);`.

- [ ] **Step 4: The tests that say a key does nothing**

These press a key to prove it does nothing. Keep each old press, and add the new one:

- `src/ui/mod.rs`, `the_terminal_look_takes_none_of_the_other_looks_editing_keys` (~17037). Change the comment to `// F2, a typed character, Backspace and Mod+Backspace are the other looks'.`. Then make the presses:

  ```rust
          harness.press(Key::F2, Modifiers::NONE);
          type_key(&mut harness, Key::Q, "q");
          harness.press(Key::Backspace, Modifiers::NONE);
          harness.press(Key::Backspace, Modifiers::COMMAND);
  ```

  Then make `untouched` also check `now.deleted.is_empty()`:

  ```rust
          let untouched = |harness: &Harness| {
              let now = edits(harness, tab, id);
              now.editor.is_none()
                  && now.cells.is_empty()
                  && now.deleted.is_empty()
                  && now.why.is_none()
          };
  ```

- `src/ui/mod.rs`, `a_sql_result_takes_none_of_the_editing_keys` (~19689). Add `harness.press(Key::Backspace, Modifiers::NONE);` before the `Modifiers::COMMAND` press.
- `src/ui/mod.rs`, `mod_s_saves_and_mod_alt_backspace_discards` (~16474). The ⌘⌫ there now marks row 2. That is still not Discard, and `cells.len()` is still 2. Change the comment to `// Mod+Backspace is not Mod+Alt+Backspace: the set stays.` (no change of words needed if it already reads so), and leave the code alone.

- [ ] **Step 5: The shortcuts dialog's list**

In `src/ui/mod.rs`, `the_shortcuts_dialog_lists_each_looks_own_editing_keys` (~1590, ~1599):

```rust
            ("⌫, ⌦", "Set NULL"),
```

```rust
            ("Backspace, Delete", "Set NULL"),
```

- [ ] **Step 6: Run the app's tests**

Run: `~/.cargo/bin/cargo test -p tabletist --lib`
Expected: PASS.

If `clearing_a_field_is_the_empty_string_and_backspace_is_null` still fails at its first plain ⌫ on the focused field, the panel's read-only text field may be taking Backspace before the keys are read. See the "egui read-only text field" memory and `src/ui/row_panel.rs`, and fix the reading order in the code, not the test. Use rubypowers:systematic-debugging.

- [ ] **Step 7: Commit**

```bash
git add src/ui
git commit -m "Press Mod+Backspace to delete rows and Backspace to set NULL in the tests"
```

---

### Task 3: ⌫ on whole rows names the delete key

**Files:**
- Modify: `src/ui/null_block_tests.rs` (append)
- Modify: `src/ui/keys.rs` (~2085-2140, and a new `rows_hint` after `delete_selected`)
- Modify: `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`

- [ ] **Step 1: Write the failing test**

Append to `src/ui/null_block_tests.rs`:

```rust
/// What the toast says, where one shows.
fn said(harness: &Harness) -> Option<String> {
    crate::ui::toast::said(&harness.ctx)
}

#[test]
fn backspace_on_whole_rows_sets_nothing_and_names_the_delete_key() {
    for (look, key) in [
        (Look::standard(), "Ctrl+Backspace"),
        (Look::macos(), "⌘⌫"),
    ] {
        let (mut harness, tab, id) = users_in(look);
        select(&mut harness, tab, id, (1, 2));
        harness.press(Key::Space, Modifiers::SHIFT);
        harness.press(Key::Backspace, Modifiers::NONE);
        assert!(edits(&harness, tab, id).cells.is_empty(), "{}", look.name);
        assert!(edits(&harness, tab, id).deleted.is_empty(), "{}", look.name);
        assert_eq!(
            said(&harness),
            Some(format!("{key} deletes the selected rows")),
            "{}",
            look.name
        );
        // The chord deletes them.
        harness.press(Key::Backspace, Modifiers::COMMAND);
        let marked: Vec<usize> = edits(&harness, tab, id).deleted.keys().copied().collect();
        assert_eq!(marked, [1], "{}", look.name);
    }
}
```

`⇧Space` selects the cursor's rows (`SelectRowsOfCursor`), giving a `Range::Rows`. If the desktop looks bind it differently, use the binding `select_rows_of_cursor` has there: run `grep -n "SelectRowsOfCursor" crates/tabletist-core/src/keymap.rs`.

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests::backspace_on_whole_rows`
Expected: FAIL. Row 1's `meta` is a pending NULL, and no toast shows.

- [ ] **Step 3: Write the toast**

In `src/ui/keys.rs`, in the function that reads the grid's keys, just before `let mut refused = None;` (~2093):

```rust
    // Backspace on whole rows sets no NULL: it was their delete, and the
    // toast names the chord that is now. Not in the terminal look, whose
    // whole rows are `V`'s and whose keys are letters.
    let whole_rows = !app.look.terminal
        && field.is_none()
        && object
            .range
            .as_ref()
            .is_some_and(crate::selection::Range::rows);
    let delete_key = written(ctx, &app.look, Command::DeleteRow);
```

Replace the SetNull block inside `ctx.input_mut(|input| { … })` (~2129):

```rust
        if on(input, Command::SetNull, scope, true).count > 0 {
            on_cell(actions);
            // A refusal is said where it was asked for.
            actions.push(match field {
                Some(_) => Action::SetFieldNull { tab, id },
                None => Action::SetNull { tab, id },
            });
        }
```

with:

```rust
        if on(input, Command::SetNull, scope, true).count > 0 {
            if whole_rows {
                refused = Some(rows_hint(delete_key.as_str(), &app.look, app.locale));
            } else {
                on_cell(actions);
                // A refusal is said where it was asked for.
                actions.push(match field {
                    Some(_) => Action::SetFieldNull { tab, id },
                    None => Action::SetNull { tab, id },
                });
            }
        }
```

Add after `fn delete_selected` (~2300):

```rust
/// What Set NULL's key says on whole rows: the key that deletes them,
/// or, where Settings › Keyboard took every key Delete row had, where to
/// give it one.
fn rows_hint(key: &str, look: &crate::theme::Look, locale: crate::i18n::Locale) -> String {
    if key.is_empty() {
        let words = crate::i18n::msgid("Delete row has no key. Set one in Settings › Keyboard");
        return look.label(&words.say(locale)).into_owned();
    }
    let words = crate::i18n::msgid("{key} deletes the selected rows").say(locale);
    crate::i18n::fill(&look.label(&words), &[("{key}", key)])
}
```

With no key left for Delete row (`written` gives the empty string), the
toast must not read " deletes the selected rows". Add a test beside
`backspace_on_whole_rows_sets_nothing_and_names_the_delete_key` that
unbinds Delete row in the keymap's overrides (see how
`src/app/keyboard_tests.rs` sets one), presses ⇧Space and ⌫, and expects
"Delete row has no key. Set one in Settings › Keyboard" and no NULL. The
new message needs its Russian and Portuguese lines in Step 5, as the
other does.

Before building:
- Check that `object` is the `&ObjectTab` this function reads `object.selection` from. Its `range` field is `pub range: Option<Range>`.
- Check that `refused` is still declared before `ctx.input_mut`, as it is today (`let mut refused = None;`). If `delete_key`'s type is not `Written`, call `.as_str()` on what `written` returns, or use `&*`. If the compiler names another type, follow it.

- [ ] **Step 4: Run the test to see it pass**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests`
Expected: PASS.

- [ ] **Step 5: The message's translations**

Run: `assets/i18n/update.sh`
Expected: the template and both catalogs gain `msgid "{key} deletes the selected rows"`, untranslated. The script then reports the two untranslated entries.

In `assets/i18n/ru.po`, set its `msgstr`:

```
msgid "{key} deletes the selected rows"
msgstr "{key} удаляет выбранные строки"
```

In `assets/i18n/pt-BR.po`:

```
msgid "{key} deletes the selected rows"
msgstr "{key} exclui as linhas selecionadas"
```

Run: `assets/i18n/update.sh --check && ~/.cargo/bin/cargo test -p tabletist-core --lib i18n`
Expected: PASS, including `every_translation_keeps_its_placeholders` and both `every_…_entry_is_translated` tests. pt-BR still needs its native review, as the open translations note says. Mention this in the PR.

- [ ] **Step 6: Commit**

```bash
git add src/ui/keys.rs src/ui/null_block_tests.rs assets/i18n
git commit -m "Name the new delete key when Backspace meets whole rows"
```

---

### Task 4: Docs

**Files:**
- Modify: `docs/src/content/docs/editing-data.md`
- Modify: `docs/src/content/docs/keyboard-shortcuts.md`

- [ ] **Step 1: editing-data.md**

Make these replacements, each line as it stands now:

1. In the `:::look{all}` table (~30):
   `| Set the value to NULL | Cmd/Ctrl+Backspace |` → `| Set the value to NULL | Backspace or Delete |`
2. In the `:::look{mac win linux}` table (~41):
   `| Set the value to NULL | Mod+Backspace |` → `| Set the value to NULL | Backspace or Delete |`
3. ~197:
   `  :key[Mod+Backspace]{omarchy="`x`"} for NULL and :key[Mod+']{omarchy="`D`"} for DEFAULT.` → `  :key[Backspace]{omarchy="`x`"} on the selected cell for NULL and :key[Mod+']{omarchy="`D`"} for DEFAULT.`
4. ~246:
   `NULL, **Set NULL** under the list sets it, as :key[Mod+Backspace]{omarchy="`x`"} does.` → `NULL, **Set NULL** under the list sets it, as :key[Backspace]{omarchy="`x`"} does on the selected cell.`
5. ~366, the whole line:

   ```markdown
   - :look[Cmd/Ctrl+Backspace or Cmd/Ctrl+Delete drops a new row that is not saved yet (`dd` in the Omarchy look).]{all}:look[:key[Mod+Backspace] or :key[Mod+Delete] drops a new row that is not saved yet.]{mac win linux}:look[`dd` drops a new row that is not saved yet.]{omarchy}
   ```

6. ~452, the whole line:

   ```markdown
   :look[Select a row and press Cmd/Ctrl+Backspace (Cmd/Ctrl+Delete works too), or press **Delete** in the row panel. In the Omarchy look the key is `dd`.]{all}:look[Select a row and press :key[Mod+Backspace] (:key[Mod+Delete] works too), or press **Delete** in the row panel.]{mac win linux}:look[Select a row and press `dd`, or press **Delete** in the row panel.]{omarchy}
   ```

7. ~469: `selected. :key[Backspace] then marks every row the selection covers. Pressed again` → `selected. :key[Mod+Backspace] then marks every row the selection covers. Pressed again`

8. After the "Delete a row" section's `:::look{mac win linux all}` block (it ends `for more, delete with a statement in the SQL editor.` and `:::`), add:

   ```markdown
   :::look{mac win linux all}
   :key[Backspace] alone sets the selected cells to NULL. On whole rows it
   sets nothing and reminds you of :key[Mod+Backspace].
   :::
   ```

- [ ] **Step 2: keyboard-shortcuts.md, the Editing table**

1. ~215: `| Backspace, Delete | [Delete the row](…` → `| Mod+Backspace, Mod+Delete | [Delete the row](…`. The rest of the row stays.
2. ~216: `:key[Backspace] then [deletes their rows](/tabletist/editing-data/#delete-a-row) |` → `:key[Backspace] then sets those that can be NULL to it ([which those are](/tabletist/editing-data/#change-a-value)), and :key[Mod+Backspace] [deletes their rows](/tabletist/editing-data/#delete-a-row) |`.
3. ~227: `| Mod+Backspace | Set NULL |` → `| Backspace, Delete | Set NULL in the selected cells. On whole rows it sets nothing and names :key[Mod+Backspace] |`

Check that the Omarchy section's table and the connection rows (~96, ~112, ~363) are untouched.

- [ ] **Step 3: Build the docs**

Run: `cd docs && npm run build 2>&1 | tail -5`
Expected: no errors. Run `npm ci` first if `node_modules` is missing.

- [ ] **Step 4: Commit**

```bash
git add docs/src/content/docs/editing-data.md docs/src/content/docs/keyboard-shortcuts.md
git commit -m "Document Delete row on Mod+Backspace and Set NULL on Backspace"
```

---

### Task 4b: The row panel footer's keys

Found while running this plan: at the panel's default width (344 pt) the
footer's one line, `Click a value or press Ctrl+I to edit · Ctrl+D ·
Ctrl+Backspace`, runs past the panel in the standard look and was cut at
`Ctrl+Backs…`. The Mac's `⌘⌫` fits. The design canvas' board "macOS and
Windows – Row panel footer, the delete key" draws the fix chosen (A):

- One line where the whole of it fits, as today.
- Else the words on the first line and both keys together on a second:
  `Ctrl+D · Ctrl+Backspace`. A line still too wide is cut at the side.
- A screen reader has the whole line either way.

**Files:** `src/ui/row_panel.rs` (a new `editing_hint` that both the
footer's height and its painting ask for its lines), `src/ui/mod.rs`
(`the_row_panel_says_how_a_value_is_edited` checks the painted footer in
every desktop look: one line on the Mac, the keys whole on their own line
in the standard look).

Commit: "Put the row panel footer's keys on a line of their own where
they don't fit".

### Task 5: The whole check

- [ ] **Step 1: Format, lint, test**

Run these one after another:

```bash
~/.cargo/bin/cargo fmt --all --check
```

```bash
~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
```

```bash
~/.cargo/bin/cargo test --locked --workspace --all-targets
```

```bash
assets/i18n/update.sh --check
```

Expected: all clean. Never loosen a test to make it pass.

- [ ] **Step 2: Look for a key named in words**

Run: `grep -rn "Backspace\|⌫" src/ui/*.rs crates/tabletist-core/src/*.rs | grep -v "_tests\|Key::Backspace\|k(\"" | grep -iv "test" | head -30`

Expected: no hand-written hint that names ⌫ for Delete row or ⌘⌫ for Set NULL. Hints come from the keymap. Fix any hint found the same way: read its key from the keymap.

- [ ] **Step 3: Check it by hand, in both desktop looks**

On a real backend with the Bookshop demo database (see the "Shots render headless" memory), in `customers`. Its `book_covers` has no `image_data`, and its `image` is binary, which Set NULL skips. Use customers 1, 2 and 4, whose `phone` holds a value: 3 and 6 are NULL already, and give Set NULL nothing to change. The keys are the macOS look's; in the standard look ⌘ is Ctrl (Ctrl+Backspace, Ctrl+Z, Ctrl+D):
- ⌫ on `phone` → NULL; on `name`, NOT NULL, the cell says why. ⌘⌫ → the row is marked, and ⌘⌫ again restores it.
- A rectangle over `name` and `phone` of customers 1 and 2, then ⌫ → NULLs in `phone` alone, then ⌘Z → back.
- ⇧Space, then ⌫ → the toast.
- In an open editor, ⌫ deletes a character and ⌘⌫ marks nothing.
- The row panel's footer reads `… · ⌘D · ⌘⌫` on macOS, and `… · Ctrl+D · Ctrl+Backspace` on a line under the words in the standard look.

Take no screenshots for GitHub.

- [ ] **Step 4: Commit any fixes**

```bash
git add -A
git commit -m "Fix what the full check found"
```

(Only if Steps 1-3 changed anything.)

## The PR's release note

> **Delete row moves to ⌘⌫ (Ctrl+Backspace on Windows and Linux).** Backspace and Delete now set the selected cells to NULL, on one cell or a whole rectangle, and ⌘Z takes it back. A row selection answers ⌫ with a reminder of the new key. Both can be rebound in Settings › Keyboard. The Omarchy look keeps `dd` and `x`.

The website's pictures of the row panel still show ⌫ in its footer. They are made again at the next pictures run (the website screenshots recipe), not in this PR.
