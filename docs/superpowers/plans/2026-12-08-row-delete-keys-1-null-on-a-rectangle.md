# Row delete keys, run 1: NULL and ⌘Z across a rectangle

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** With a rectangle of cells selected, Set NULL (today ⌘⌫ / Ctrl+Backspace, Omarchy `x`) sets every cell of it to NULL, and Undo one cell (⌘Z / Ctrl+Z, `u`) reverts every cell of it. No key moves in this run.

**Architecture:** One new reader on `ObjectTab`, `block_cells`, lists the cells a rectangle covers in the grid's order, or the cursor's cell alone with whole rows or no range. `App::set_null` (grid place) and a new `App::revert_cells` (behind `Action::RevertCell`) walk that list with today's per-cell rules. The keys and the UI do not change: they already send `Action::SetNull` and `Action::RevertCell { cell: None }`.

**Tech Stack:** Rust, egui. Tests use the headless `crate::testing::Harness`.

**Spec:** `docs/superpowers/specs/2026-12-08-row-delete-and-null-keys-design.md` (changes 2 and 3; departures D1, D3, D4).

---

## Departures

These come from the spec, and the plan builds them as written there. Each needs a yes before Task 1:

| # | What the design says | What this run does |
| --- | --- | --- |
| D1 | "One undo step" for a NULL over several cells. | ⌘Z with the same rectangle selected reverts all of its cells. There is still no undo history. |
| D3 | Set to run 2 has NULL on selections, `:null` and the status line. | Only Set NULL's key comes here. Set DEFAULT on a rectangle stays one cell, until Set to run 2. |
| D4 | — | Cells a rectangle cannot take NULL in (NOT NULL, locked, marked rows) are left as they are, with nothing said. The exception: no cell took a NULL and the cursor's own column is NOT NULL. Then the cursor's cell says why, as it does today. |

## Files

- Modify `crates/tabletist-core/src/model.rs`:
  - add `ObjectTab::block_cells`, next to `selected_rows` (~5503);
  - add a unit test in `mod tests` (~7940, next to `covers`).
- Modify `src/app/editing.rs`:
  - make `set_null` (~1691) walk `block_cells` on the grid;
  - add `revert_cells`.
- Modify `src/app.rs`:
  - `Action::RevertCell` (~2154) calls `revert_cells`;
  - register `null_block_tests`.
- Create `src/app/null_block_tests.rs`: the reducer's tests.
- Create `src/ui/null_block_tests.rs` and register it in `src/ui/mod.rs`: the keys, pressed, in both desktop looks.
- Modify `docs/src/content/docs/editing-data.md`: a sentence on Set NULL and undo over a selection.

Build with `~/.cargo/bin/cargo` (the mise shim fails). Use the worktree's own `target/`, never `/tmp`.

---

### Task 1: `ObjectTab::block_cells`

**Files:**
- Modify: `crates/tabletist-core/src/model.rs` (after `selected_rows`, ~5506; test after `an_extend_selects_the_cells_from_the_anchor_to_the_cursor`, ~7950)

- [ ] **Step 1: Write the failing test**

In `crates/tabletist-core/src/model.rs`, `mod tests`, right after the test `an_extend_selects_the_cells_from_the_anchor_to_the_cursor`:

```rust
    #[test]
    fn a_rectangle_lists_its_cells_row_by_row_and_rows_list_the_cursor() {
        let cell = |row, col| CellPos { row, col };
        let mut tab = covers(5);
        // No cursor, no cells.
        assert!(tab.block_cells().is_empty());
        // No range: the cursor's cell.
        tab.set_cursor(Some(cell(1, 2)), Reach::End);
        assert_eq!(tab.block_cells(), [cell(1, 2)]);
        // A rectangle from (1, 2) to (2, 3), drawn up and to the left too.
        tab.set_cursor(Some(cell(2, 3)), Reach::Extend);
        assert_eq!(
            tab.block_cells(),
            [cell(1, 2), cell(1, 3), cell(2, 2), cell(2, 3)]
        );
        tab.set_cursor(Some(cell(0, 1)), Reach::Extend);
        assert_eq!(
            tab.block_cells(),
            [cell(0, 1), cell(0, 2), cell(1, 1), cell(1, 2)]
        );
        // Whole rows: the cursor's cell alone.
        tab.set_cursor(Some(cell(3, 2)), Reach::End);
        tab.select_rows_of_cursor();
        assert!(tab.range.as_ref().is_some_and(crate::selection::Range::rows));
        assert_eq!(tab.block_cells(), [cell(3, 2)]);
    }
```

- [ ] **Step 2: Run it to see it fail**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib a_rectangle_lists_its_cells`
Expected: a compile error, `no method named block_cells found for struct ObjectTab`.

- [ ] **Step 3: Write `block_cells`**

In `impl ObjectTab`, right after `selected_rows`:

```rust
    /// The cells a key that acts on cells acts on (Set NULL, Undo one
    /// cell): every cell of a rectangle, row by row in the grid's order,
    /// or the cursor's alone with whole rows or no range. Empty with no
    /// cursor.
    pub fn block_cells(&self) -> Vec<CellPos> {
        let Some(cursor) = self.selection else {
            return Vec::new();
        };
        let width = self.page().map_or(0, |page| page.columns.len());
        let Some(block) = self.selected().and_then(|selected| selected.block(width)) else {
            return vec![cursor];
        };
        let order = self.order();
        (block.rows.0..=block.rows.1)
            .filter_map(|place| order.row(place))
            .flat_map(|row| (block.cols.0..=block.cols.1).map(move |col| CellPos { row, col }))
            .collect()
    }
```

- [ ] **Step 4: Run it to see it pass**

Run: `~/.cargo/bin/cargo test -p tabletist-core --lib a_rectangle_lists_its_cells`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/model.rs
git commit -m "List the cells a rectangle covers, for the keys that act on cells"
```

---

### Task 2: Set NULL over a rectangle

**Files:**
- Create: `src/app/null_block_tests.rs`
- Modify: `src/app.rs` (module list, ~40)
- Modify: `src/app/editing.rs:1689-1735` (`set_null`)

- [ ] **Step 1: Register the test module**

In `src/app.rs`, after `mod keyboard_tests;` (~40):

```rust
#[cfg(test)]
mod null_block_tests;
```

- [ ] **Step 2: Write the failing tests**

Create `src/app/null_block_tests.rs`:

```rust
//! Set NULL and Undo one cell over a rectangle of cells
//! (`docs/superpowers/specs/2026-12-08-row-delete-and-null-keys-design.md`,
//! changes 2 and 3), on the `users` table of the fixtures: `id` is the
//! key, `email` is NOT NULL, `meta` may be NULL.

use super::*;
use crate::model::{CellPos, ConnTabId, TabId};
use crate::testing::Harness;
use tabletist_db::Value;

fn at(row: usize, col: usize) -> CellPos {
    CellPos { row, col }
}

/// The `users` table, four rows, each `meta` holding a value.
fn users(harness: &mut Harness) -> (ConnTabId, TabId) {
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("main", "users"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(crate::fixtures::fixture_structure());
    let mut page = crate::fixtures::page(4, false);
    for row in &mut page.rows {
        row[2] = Value::Text(r#"{"plan":"pro"}"#.into());
    }
    harness.answer_rows(page);
    let id = harness
        .app
        .workspace(tab)
        .and_then(|workspace| workspace.active_tab)
        .expect("the table's tab is open");
    (tab, id)
}

fn object(harness: &Harness, tab: ConnTabId, id: TabId) -> &crate::model::ObjectTab {
    harness.app.workspace(tab).unwrap().object_tab(id).unwrap()
}

/// The pending cells, by row and column, each `true` where it is NULL.
fn pending(harness: &Harness, tab: ConnTabId, id: TabId) -> Vec<((usize, usize), bool)> {
    object(harness, tab, id)
        .edits
        .cells
        .iter()
        .map(|(key, cell)| (*key, matches!(cell.new, NewValue::Null)))
        .collect()
}

/// Puts the cursor on `from` and draws the rectangle to `to`, as Shift
/// with the arrows does.
fn rectangle(harness: &mut Harness, tab: ConnTabId, id: TabId, from: CellPos, to: CellPos) {
    harness.app.apply(Action::SelectCell { tab, id, cell: from });
    harness.app.apply(Action::ExtendBy {
        tab,
        id,
        rows: to.row as isize - from.row as isize,
        cols: to.col as isize - from.col as isize,
    });
}

#[test]
fn null_is_set_in_every_cell_of_a_rectangle_its_column_takes() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    // `email` and `meta` of rows 0 to 2: `email` takes no NULL.
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(
        pending(&harness, tab, id),
        [((0, 2), true), ((1, 2), true), ((2, 2), true)]
    );
    // Some cell took a NULL: nothing is said of `email`.
    assert!(object(&harness, tab, id).edits.why.is_none());
    // The rectangle stands, for the undo.
    assert_eq!(object(&harness, tab, id).block_cells().len(), 6);
}

#[test]
fn a_rectangle_of_not_null_cells_says_why_on_the_cursor() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 1));
    harness.app.apply(Action::SetNull { tab, id });
    assert!(pending(&harness, tab, id).is_empty());
    assert_eq!(
        object(&harness, tab, id).edits.why,
        Some((at(2, 1), crate::edit::Lock::NotNull))
    );
}

#[test]
fn a_cell_that_loaded_null_has_its_change_reverted() {
    let mut harness = Harness::new();
    let (tab, id) = harness.editable();
    // The fixture's `meta` is NULL from row 1 down. A value typed into
    // rows 1 and 2 is pending.
    for row in [1, 2] {
        harness.app.apply(Action::SelectCell { tab, id, cell: at(row, 2) });
        harness.app.apply(Action::EditCell {
            tab,
            id,
            cell: at(row, 2),
            start: crate::model::EditStart::Typed("{}".into()),
        });
        let then = crate::model::Advance::Stay;
        harness.app.apply(Action::CommitEdit { tab, id, then });
    }
    assert_eq!(pending(&harness, tab, id).len(), 2);
    // NULL over rows 0 to 2: row 0 becomes NULL, rows 1 and 2 go back.
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(pending(&harness, tab, id), [((0, 2), true)]);
}

#[test]
fn a_field_of_the_row_panel_sets_its_own_cell_alone() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetFieldNull { tab, id });
    assert_eq!(pending(&harness, tab, id), [((2, 2), true)]);
}

#[test]
fn a_marked_row_in_the_rectangle_stays_marked() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    harness.app.apply(Action::SelectCell { tab, id, cell: at(1, 2) });
    harness.app.apply(Action::DeleteRow { tab, id });
    assert!(object(&harness, tab, id).edits.deleted.contains_key(&1));
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(pending(&harness, tab, id), [((0, 2), true), ((2, 2), true)]);
    assert!(object(&harness, tab, id).edits.deleted.contains_key(&1));
}
```

The names used here were checked when the plan was written:
- `Action::CommitEdit { tab, id, then: Advance }`;
- `EditStart::Typed(String)`;
- `Lock`, which derives `PartialEq`.

The fixture's `meta` is a JSON column, so the typed `{}` passes its check and the cell is pending once committed.

- [ ] **Step 3: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests`
Expected: `null_is_set_in_every_cell_of_a_rectangle_its_column_takes` and `a_marked_row_in_the_rectangle_stays_marked` FAIL, with only the cursor's cell pending. `a_rectangle_of_not_null_cells_says_why_on_the_cursor` and `a_field_of_the_row_panel_sets_its_own_cell_alone` already pass, since today's code acts on the cursor alone. `a_cell_that_loaded_null_has_its_change_reverted` FAILS, with row 1 still pending.

- [ ] **Step 4: Write the rectangle's Set NULL**

In `src/app/editing.rs`, replace the whole of `set_null` (from its doc comment `/// Makes the selected cell NULL` to its closing brace) with:

```rust
    /// Makes the selected cells NULL where their columns take one: every
    /// cell of a rectangle on the grid, the field's own cell in the row
    /// panel (`place`). A cell that loaded NULL has its change reverted.
    /// Cells NULL cannot go in are left as they are. Where none took one
    /// and the cursor's column takes none, the cursor's cell says why, at
    /// `place`: where it was asked for.
    pub(super) fn set_null(&mut self, tab: ConnTabId, id: TabId, place: EditorPlace) {
        let verdict = self.table(tab, id, |table, object| {
            let cursor = object.selection?;
            if object.edits.editor.is_some() {
                return None;
            }
            let cells = match place {
                EditorPlace::Panel => vec![cursor],
                EditorPlace::Grid => object.block_cells(),
            };
            let set: Vec<(CellPos, bool)> = cells
                .into_iter()
                .filter(|cell| table.lock(*cell).is_none())
                .filter(|cell| table.column(cell.col).is_some_and(|column| column.nullable))
                .map(|cell| {
                    // A new row's cell loaded nothing: NULL is a value set
                    // in it.
                    let changed = table.loaded(cell).is_none_or(|loaded| !loaded.is_null());
                    (cell, changed)
                })
                .collect();
            let refused = set.is_empty()
                && table.lock(cursor).is_none()
                && table.column(cursor.col).is_some_and(|column| !column.nullable);
            Some((cursor, set, refused))
        });
        let Some(Some((cursor, set, refused))) = verdict else {
            return;
        };
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        if refused {
            // Refused, and the cell says why.
            object.edits.why = Some((cursor, Lock::NotNull));
            object.edits.why_place = place;
            return;
        }
        if set.is_empty() {
            return;
        }
        object.edits.why = None;
        for (cell, changed) in &set {
            let key = (cell.row, cell.col);
            if *changed {
                let null = Pending {
                    new: NewValue::Null,
                    state: State::Ready,
                };
                object.edits.put(key, null);
            } else {
                object.edits.revert(key);
            }
        }
        if set.iter().any(|(_, changed)| *changed) {
            // As opening an editor does: a tab with a pending cell is no
            // preview for the next single click to replace.
            object.pinned = true;
        }
        object.fields = None;
    }
```

If `CellPos` is not yet imported in `editing.rs`, add it to the `use crate::model::{…}` line.

- [ ] **Step 5: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests`
Expected: all five PASS.

Then run the single-cell tests that already exist:

`~/.cargo/bin/cargo test -p tabletist --lib -- null set_null mod_backspace`

Expected: PASS. In particular, `null_is_set_only_where_the_column_allows_it_and_one_cell_is_reverted` and `set_null_says_why_where_the_column_takes_none` must pass.

- [ ] **Step 6: Commit**

```bash
git add src/app.rs src/app/editing.rs src/app/null_block_tests.rs
git commit -m "Set NULL in every cell of a selected rectangle"
```

---

### Task 3: Undo one cell over a rectangle

**Files:**
- Modify: `src/app/null_block_tests.rs` (append)
- Modify: `src/app/editing.rs` (new `revert_cells`, after `set_null`)
- Modify: `src/app.rs:2154-2171` (`Action::RevertCell`)

- [ ] **Step 1: Write the failing tests**

Append to `src/app/null_block_tests.rs`:

```rust
#[test]
fn undo_on_the_rectangle_takes_the_whole_null_back() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    assert_eq!(pending(&harness, tab, id).len(), 3);
    harness.app.apply(Action::RevertCell { tab, id, cell: None });
    assert!(pending(&harness, tab, id).is_empty());
}

#[test]
fn undo_with_no_range_reverts_the_cursor_cell_alone() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    rectangle(&mut harness, tab, id, at(0, 2), at(2, 2));
    harness.app.apply(Action::SetNull { tab, id });
    harness.app.apply(Action::SelectCell { tab, id, cell: at(1, 2) });
    harness.app.apply(Action::RevertCell { tab, id, cell: None });
    assert_eq!(pending(&harness, tab, id), [((0, 2), true), ((2, 2), true)]);
}

#[test]
fn undo_on_the_rectangle_restores_a_marked_row_once() {
    let mut harness = Harness::new();
    let (tab, id) = users(&mut harness);
    harness.app.apply(Action::SelectCell { tab, id, cell: at(1, 2) });
    harness.app.apply(Action::DeleteRow { tab, id });
    // Two columns of the marked row are in the rectangle.
    rectangle(&mut harness, tab, id, at(0, 1), at(2, 2));
    harness.app.apply(Action::RevertCell { tab, id, cell: None });
    assert!(object(&harness, tab, id).edits.deleted.is_empty());
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests::undo`
Expected:
- `undo_on_the_rectangle_takes_the_whole_null_back` FAILS: two cells stay pending.
- `undo_on_the_rectangle_restores_a_marked_row_once` FAILS: row 1 is still marked, because the cursor is on row 2.
- `undo_with_no_range_reverts_the_cursor_cell_alone` PASSES already.

- [ ] **Step 3: Write `revert_cells`**

In `src/app/editing.rs`, right after `set_null`:

```rust
    /// Undo one cell: the cell `cell` names, or with none the selection's,
    /// every cell of a rectangle or the cursor's. A cell of a row marked
    /// for deletion takes the mark back instead, once for the row: its
    /// cells are not the set's until it is restored. Nothing under a
    /// save, whose answer is put into this set, or with an editor open.
    pub(super) fn revert_cells(&mut self, tab: ConnTabId, id: TabId, cell: Option<CellPos>) {
        let Some(object) = self.object_tab_mut(tab, id) else {
            return;
        };
        if object.edits.editor.is_some() || object.edits.saving.is_some() {
            return;
        }
        let cells = match cell {
            Some(cell) => vec![cell],
            None => object.block_cells(),
        };
        let mut marked: Vec<usize> = Vec::new();
        for cell in cells {
            if object.edits.deleted.contains_key(&cell.row) {
                if !marked.contains(&cell.row) {
                    marked.push(cell.row);
                }
            } else {
                object.edits.revert((cell.row, cell.col));
                object.fields = None;
            }
        }
        for row in marked {
            self.restore(tab, id, row);
        }
    }
```

- [ ] **Step 4: Send `Action::RevertCell` to it**

In `src/app.rs`, replace the whole `Action::RevertCell { tab, id, cell } => { … }` arm (~2154-2171, up to the arm `Action::DiscardEdits`) with:

```rust
            Action::RevertCell { tab, id, cell } => self.revert_cells(tab, id, cell),
```

- [ ] **Step 5: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests`
Expected: all eight PASS.

Run: `~/.cargo/bin/cargo test -p tabletist --lib -- revert undo restore`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add src/app.rs src/app/editing.rs src/app/null_block_tests.rs
git commit -m "Undo one cell reverts every cell of a selected rectangle"
```

---

### Task 4: The keys, pressed

**Files:**
- Create: `src/ui/null_block_tests.rs`
- Modify: `src/ui/mod.rs` (module list, after `mod delete_tests;`, ~52)

- [ ] **Step 1: Register the module**

In `src/ui/mod.rs`, after `mod delete_tests;`:

```rust
#[cfg(test)]
mod null_block_tests;
```

- [ ] **Step 2: Write the test**

Create `src/ui/null_block_tests.rs`:

```rust
//! Set NULL and Undo one cell pressed over a rectangle of cells, in the
//! desktop looks (`docs/superpowers/specs/2026-12-08-row-delete-and-null-keys-design.md`).

use egui::{Key, Modifiers};
use tabletist_db::Value;

use super::insert_audit_tests::{edits, select};
use crate::model::{Action, ConnTabId, Pane, TabId};
use crate::testing::Harness;
use crate::theme::Look;

/// The `users` table, four rows, each `meta` holding a value, the grid
/// holding the keyboard.
fn users_in(look: Look) -> (Harness, ConnTabId, TabId) {
    let mut harness = Harness::new();
    harness.set_look(look);
    let tab = harness.connect_fake_as(false);
    harness.app.apply(Action::OpenObject {
        tab,
        object: tabletist_db::ObjectRef::new("main", "users"),
        kind: tabletist_db::ObjectKind::Table,
        pin: true,
    });
    harness.answer_structure(crate::fixtures::fixture_structure());
    let mut page = crate::fixtures::page(4, false);
    for row in &mut page.rows {
        row[2] = Value::Text(r#"{"plan":"pro"}"#.into());
    }
    harness.answer_rows(page);
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
    harness.settle();
    (harness, tab, id)
}

/// The keys of this run: Set NULL, then Undo one cell.
const NULL: (Key, Modifiers) = (Key::Backspace, Modifiers::COMMAND);
const UNDO: (Key, Modifiers) = (Key::Z, Modifiers::COMMAND);

#[test]
fn the_null_key_sets_a_rectangle_and_undo_takes_it_back() {
    for look in [Look::standard(), Look::macos()] {
        let (mut harness, tab, id) = users_in(look);
        // `email` and `meta` of rows 0 to 2.
        select(&mut harness, tab, id, (0, 1));
        harness.press(Key::ArrowDown, Modifiers::SHIFT);
        harness.press(Key::ArrowDown, Modifiers::SHIFT);
        harness.press(Key::ArrowRight, Modifiers::SHIFT);
        harness.press(NULL.0, NULL.1);
        let nulls: Vec<(usize, usize)> = edits(&harness, tab, id).cells.keys().copied().collect();
        assert_eq!(nulls, [(0, 2), (1, 2), (2, 2)], "{}", look.name);
        assert!(edits(&harness, tab, id).deleted.is_empty(), "{}", look.name);
        harness.press(UNDO.0, UNDO.1);
        assert!(edits(&harness, tab, id).cells.is_empty(), "{}", look.name);
    }
}
```

- [ ] **Step 3: Run it**

Run: `~/.cargo/bin/cargo test -p tabletist --lib null_block_tests::the_null_key`
Expected: PASS. Tasks 2 and 3 made the reducer act on the rectangle, and the keys already send those actions. If it fails because ⌘Z is taken first by something else in the grid, debug that before going on (rubypowers:systematic-debugging). Do not change the test.

- [ ] **Step 4: Commit**

```bash
git add src/ui/mod.rs src/ui/null_block_tests.rs
git commit -m "Press Set NULL and Undo over a rectangle in the desktop looks"
```

---

### Task 5: Docs

**Files:**
- Modify: `docs/src/content/docs/editing-data.md:49-50`

- [ ] **Step 1: Say it**

Replace these two lines:

```markdown
Set NULL on a column that cannot be NULL does nothing, and the cell says
why. Pressed on a field of the row panel, the field says it.
```

with:

```markdown
Set NULL on a column that cannot be NULL does nothing, and the cell says
why. Pressed on a field of the row panel, the field says it.

With a rectangle of cells selected (:key[Shift] with the arrows, or a
drag), Set NULL sets every cell of it that can be edited and whose column
can be NULL, and leaves the others as they are. It says why only where no
cell of the rectangle took a NULL and the selected cell's column cannot
be NULL. Pressed on a field of the row panel, Set NULL and Undo act on
that field's cell alone, though a rectangle is still selected in the
grid; on a marked row, Undo there restores the whole row, with the edits
it had.

:::caution
Set NULL on a cell that loaded as NULL puts it back as it loaded: an edit
pending there goes, and Undo cannot bring it back.

Undo in the grid, with a rectangle still selected, takes back every
pending change in it, not only the NULLs: each cell of a row that is not
marked goes back to the value it loaded with, the cells Set NULL left
alone too. A marked row it crosses is restored with the edits it had
when it was marked, as [Delete a row](/tabletist/editing-data/#delete-a-row)
says. It does not ask first.
:::
```

Undo does not give back the state just before Set NULL: there is no undo
history, so an edit made earlier in the rectangle goes too, except in a
marked row, which `Edits::restore` brings back with its pending edits. A
field of the row panel sends its own cell, so neither key reaches the
rest of the rectangle from there. The caution
says so, as AGENTS.md asks of edits dropped without asking.

- [ ] **Step 2: Build the docs**

Run: `cd docs && npm run build 2>&1 | tail -5`
Expected: the build ends without errors. If `node_modules` is missing, run `npm ci` first.

- [ ] **Step 3: Commit**

```bash
git add docs/src/content/docs/editing-data.md
git commit -m "Say what Set NULL and Undo do over a selection of cells"
```

---

### Task 6: The whole check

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

Expected: no format diff, no warnings, and every test passing. Fix whatever fails. A test that fails here must not be loosened to pass: find out why it fails.

- [ ] **Step 2: Look at it by eye**

In a throwaway shots-style scene (see the "Shots render headless" memory), draw a rectangle over `book_images.image_data` and one NOT NULL column: the shots data has that column. On a real backend with the Bookshop demo database, which has no `image_data` (its `book_covers.image` is binary, so Set NULL skips it), use nullable `customers.phone` beside NOT NULL `customers.name`, over customers 1 and 2 (3 and 6 have no phone already). Press ⌘⌫ (Ctrl+Backspace in the standard look), see the NULLs, then press ⌘Z (Ctrl+Z). Take no picture for GitHub.

- [ ] **Step 3: Commit any fixes**

```bash
git add -A
git commit -m "Fix what the full check found"
```

(Only if Step 1 changed anything.)
