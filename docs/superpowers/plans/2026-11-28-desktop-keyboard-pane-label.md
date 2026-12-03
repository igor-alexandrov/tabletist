# Which pane has the keyboard, on the desktop looks: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On the macOS and Windows looks, a pill at the left end of the
status bar names the pane the shortcuts go to (Tables, Data, Structure,
DDL, SQL editor, Results, Row panel, Agents, Start), the same after a
click, F6 or a key, and none while a dialog is open (issue #378).

**Spec:** `docs/superpowers/specs/2026-11-28-desktop-keyboard-pane-label-design.md`

**Architecture:** `pane_hints::Named::of` says which pane has the keyboard:
none while a dialog is up, then the start screen's focus region,
`Held::of` (the Omarchy status line's rule), the SQL script's focus,
`workspace.pane` (unless a text field in the view's own region has the
keyboard, as the DDL text does) and the view in front. `focus.rs` answers whether a dialog is up (`dialog_open`) and which
region the keyboard is in (`focused_region`). `widgets::pane_pill` and
`paint_pane_pill` draw the pill. Each desktop status bar draws it first;
where a bar runs short of room its right end gives way.

**Tech stack:** Rust, egui, `crate::testing::Harness`. Cargo is
`~/.cargo/bin/cargo`; set `CARGO_TARGET_DIR` to the worktree's `target/`.
GNU gettext 1.0 for `assets/i18n/update.sh`.

**Base:** `5673077e` (the spec's commit on `claude/github-issue-378-7f0f3b`).
Every diff below applies to the tree after the step before it with
`git apply`.

---

## File map

- Create `src/ui/keyboard_pane_tests.rs`: the harness tests, reading the
  pill as the text on a fill of the palette's `selection` at the window's
  foot.
- Modify `src/ui/mod.rs`: declare `keyboard_pane_tests`.
- Modify `src/ui/focus.rs`: `dialog_open`; `focused_region`, noted by
  `paint` once the frame is drawn (`note_region`, which asks for one more
  frame when it changes); `round` and `focused_at` shared with F6.
  `focused_at` reads the focused widget's laid-out rect through
  `ctx.viewport`, not `ctx.read_response`: a response reads the frame's
  clicks, and a click elsewhere takes a text field's focus away (the row
  panel editor's Format link closed the editor,
  `ui::tests::the_format_link_lays_a_document_out_and_keeps_its_editor_open`).
- Modify `src/ui/pane_hints.rs`: `Named`, `Named::of`, `Named::word`; the
  module's doc now covers both looks.
- Modify `src/ui/widgets.rs`: `pane_pill_width`, `paint_pane_pill`,
  `pane_pill` (20 pt high, 8 pt in from its ends, the look's radius up to
  6, `TextRole::Tag` in `palette.accent_hover` on `palette.selection`).
- Modify `src/ui/data_view.rs` (`footer`): the pill first; the selection
  note, then the time, give way where the room runs out, counting the
  notes the left side draws (Filtered, Count, Unordered).
- Modify `assets/i18n/*`: `update.sh` adds "Row panel" and the new
  references; Russian and pt-BR get a translation.
- Modify `src/ui/ddl.rs` (`footer`, now handed `(object, driver)` as one
  argument and an `Option<Named>`; its "Not included" note gives way) and
  its caller `src/ui/workspace.rs` (`ddl_footer`).
- Modify `src/ui/sql_editor.rs` (`footer`): the pill first, counted in
  what gives way.
- Modify `src/ui/agents.rs` (`status_bar`): the pill first; "{key} shows
  this tab" gives way. Modify `src/ui/start.rs` (`status_bar`): the pill
  first (its invite fits at every real width, so nothing gives way).
- Modify `docs/_guide/macos.md` and `docs/_reference/keyboard-shortcuts.md`:
  a paragraph on the pill.

## Before you start

- Read the spec, its "Found while drafting" section above all: the start
  screen's rule, what gives way and the DDL text's rule go past the design
  as first drawn, and Igor said yes to all three.
- `cargo test` here runs the whole workspace and stops at the first crate
  that fails, hiding the rest: add `--no-fail-fast` when a run fails.
  `backend::tests::a_cancel_of_an_opens_rows_leaves_its_structure` in
  `tabletist-core` failed twice under load while this plan was checked
  (the structure read came back failed) and passed every time alone:
  rerun it alone before you suspect this change, which does not touch
  that crate.

## Task 1: The pane rule, the pill, and the table's footer

Ships on its own: the Data and Structure views name the pane.

**Files:** `src/ui/keyboard_pane_tests.rs` (new), `src/ui/mod.rs`,
`src/ui/focus.rs`, `src/ui/pane_hints.rs`, `src/ui/widgets.rs`,
`src/ui/data_view.rs`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`,
`assets/i18n/pt-BR.po`.

- [ ] **Step 1: Write the failing tests**

Declare the test module and add the file:

```diff
diff --git a/src/ui/keyboard_pane_tests.rs b/src/ui/keyboard_pane_tests.rs
new file mode 100644
--- /dev/null
+++ b/src/ui/keyboard_pane_tests.rs
@@ -0,0 +1,330 @@
+//! The macOS and Windows looks' status bars name the pane that has the
+//! keyboard, in a pill at their left end: the same after a click, F6 or a
+//! shortcut, and none while a dialog has the keyboard (#378).
+
+use egui::accesskit::Role;
+use egui::{Key, Modifiers, Rect};
+use tabletist_db::{ObjectKind, ObjectRef};
+
+use super::ddl_tests::set_view;
+use super::insert_audit_tests::{covers_in, select};
+use crate::model::{Action, ConnTabId, ObjectView, Pane};
+use crate::testing::{Harness, bookshop_objects, fixture_connection};
+use crate::theme::Look;
+
+/// The desktop looks: macOS and Windows.
+const DESKTOP: [Look; 2] = [Look::macos(), Look::standard()];
+
+/// The word in the status bar's pill, if the last frame painted one: the
+/// text that stands on a fill of the selection's tone at the window's foot.
+fn pill(harness: &Harness) -> Option<String> {
+    let foot = harness.size.y - 40.0;
+    let selection = harness.app.palette.selection;
+    let pills: Vec<Rect> = harness
+        .fills
+        .iter()
+        .filter(|(rect, color)| *color == selection && rect.top() >= foot && rect.height() <= 20.5)
+        .map(|(rect, _)| *rect)
+        .collect();
+    harness
+        .text_rects
+        .iter()
+        .find(|(_, rect)| pills.iter().any(|pill| pill.contains_rect(*rect)))
+        .map(|(text, _)| text.clone())
+}
+
+/// Whether the pill says `word`, once the frames have settled.
+fn shows(harness: &mut Harness, word: &str) -> bool {
+    harness.settle();
+    pill(harness).as_deref() == Some(word)
+}
+
+/// Fails unless the pill says `word`, in `look`.
+fn expect(harness: &mut Harness, look: Look, word: &str) {
+    assert!(
+        shows(harness, word),
+        "{}: {word} expected, {:?} shown",
+        look.name,
+        pill(harness)
+    );
+}
+
+/// A Bookshop connection in `look`, its `authors` table open with its
+/// first page read.
+fn authors(look: Look) -> (Harness, ConnTabId) {
+    let mut harness = Harness::new();
+    harness.set_look(look);
+    let tab = harness.connect_with(fixture_connection(), bookshop_objects());
+    harness.app.apply(Action::OpenObject {
+        tab,
+        object: ObjectRef::new("main", "authors"),
+        kind: ObjectKind::Table,
+        pin: true,
+    });
+    harness.answer_rows(crate::testing::page(3, false));
+    harness.settle();
+    (harness, tab)
+}
+
+/// What has the keyboard, as a screen reader has it: its name and role.
+fn focused(harness: &mut Harness) -> (String, Role) {
+    let tree = harness.settle();
+    let role = tree
+        .nodes
+        .iter()
+        .find(|(id, _)| *id == tree.focus)
+        .map_or(Role::Unknown, |(_, node)| node.role());
+    (super::tests::focused_name(&tree), role)
+}
+
+/// Steps with F6 until the keyboard is on the node `name` with `role`:
+/// the grid is a group named Rows, the switch's tab another Rows.
+fn reach(harness: &mut Harness, name: &str, role: Role) {
+    let mut seen = vec![focused(harness)];
+    while seen
+        .last()
+        .is_none_or(|last| last.0 != name || last.1 != role)
+    {
+        assert!(seen.len() <= 12, "{name} not reached: {seen:?}");
+        harness.press(Key::F6, Modifiers::NONE);
+        seen.push(focused(harness));
+    }
+}
+
+/// A click at `pos`, as the pointer makes it.
+fn click_at(harness: &mut Harness, pos: egui::Pos2) {
+    let button = |pressed| egui::Event::PointerButton {
+        pos,
+        button: egui::PointerButton::Primary,
+        pressed,
+        modifiers: Modifiers::NONE,
+    };
+    harness.frame(vec![egui::Event::PointerMoved(pos)]);
+    harness.frame(vec![button(true)]);
+    harness.frame(vec![button(false)]);
+    harness.settle();
+}
+
+/// A click on the first cell of the first row.
+fn click_cell(harness: &mut Harness) {
+    let tree = harness.settle();
+    let at = crate::testing::bounds(&tree, "Row 1", Role::Button).expect("the row");
+    let gutter = crate::ui::grid::gutter(&harness.app.look);
+    click_at(harness, at.left_center() + egui::vec2(gutter + 10.0, 0.0));
+}
+
+/// A click on the tree's row of `name`.
+fn click_tree_row(harness: &mut Harness, name: &str) {
+    let tree = harness.settle();
+    let row = crate::testing::tree_row(&tree, name).expect("the row");
+    let (_, node) = tree.nodes.iter().find(|(id, _)| *id == row).unwrap();
+    let at = node.bounds().expect("its bounds");
+    let middle = ((at.y0 + at.y1) / 2.0) as f32;
+    click_at(harness, egui::pos2(at.x0 as f32 + 40.0, middle));
+}
+
+/// The tree and the rows, each reached by F6 and by a click: the pill
+/// says the same either way.
+#[test]
+fn f6_and_a_click_name_the_same_pane() {
+    for look in DESKTOP {
+        let (mut harness, _) = authors(look);
+        reach(&mut harness, "Objects", Role::Tree);
+        expect(&mut harness, look, "Tables");
+        reach(&mut harness, "Rows", Role::Group);
+        expect(&mut harness, look, "Data");
+        click_tree_row(&mut harness, "authors");
+        expect(&mut harness, look, "Tables");
+        click_cell(&mut harness);
+        expect(&mut harness, look, "Data");
+    }
+}
+
+/// With the keyboard on a control between the panes, the pill names the
+/// pane the shortcuts reach from it: on the switch's Rows tab after the
+/// rows, the rows; on the table's tab after the tree, the tree.
+#[test]
+fn on_a_control_the_pill_names_where_the_shortcuts_go() {
+    for look in DESKTOP {
+        let (mut harness, tab) = authors(look);
+        reach(&mut harness, "Rows", Role::Group);
+        harness.press(Key::F6, Modifiers::SHIFT);
+        assert_eq!(focused(&mut harness), ("Rows".to_string(), Role::Tab));
+        assert_eq!(harness.app.workspace(tab).unwrap().pane, Pane::Grid);
+        expect(&mut harness, look, "Data");
+        reach(&mut harness, "Objects", Role::Tree);
+        reach(&mut harness, "authors tab", Role::Button);
+        assert_eq!(harness.app.workspace(tab).unwrap().pane, Pane::Tree);
+        expect(&mut harness, look, "Tables");
+    }
+}
+
+/// A cell being edited is the rows' own: the pill still says Data.
+#[test]
+fn a_cell_being_edited_counts_as_the_rows() {
+    for look in DESKTOP {
+        let (mut harness, tab, id) = covers_in(look);
+        let cell = crate::model::CellPos { row: 0, col: 1 };
+        let start = crate::model::EditStart::Value;
+        harness.app.apply(Action::EditCell {
+            tab,
+            id,
+            cell,
+            start,
+        });
+        harness.settle();
+        assert!(harness.ctx.text_edit_focused(), "{}", look.name);
+        expect(&mut harness, look, "Data");
+    }
+}
+
+/// The row panel's fields have the keyboard after Cmd+I on a row, and Esc
+/// gives it back to the rows.
+#[test]
+fn the_row_panel_is_named_while_its_fields_have_the_keyboard() {
+    for look in DESKTOP {
+        let (mut harness, tab, id) = covers_in(look);
+        select(&mut harness, tab, id, (0, 1));
+        expect(&mut harness, look, "Data");
+        harness.press(Key::I, Modifiers::COMMAND);
+        expect(&mut harness, look, "Row panel");
+        harness.press(Key::Escape, Modifiers::NONE);
+        expect(&mut harness, look, "Data");
+    }
+}
+
+/// The Structure view names itself.
+#[test]
+fn the_structure_view_is_named() {
+    for look in DESKTOP {
+        let (mut harness, tab, id) = covers_in(look);
+        set_view(&mut harness, tab, id, ObjectView::Structure);
+        expect(&mut harness, look, "Structure");
+    }
+}
+
+/// Where the table's footer runs short of room the pill stays, and what
+/// is selected gives way first.
+#[test]
+fn a_narrow_footer_keeps_the_pill_and_drops_the_selection_first() {
+    for look in DESKTOP {
+        for (width, kept) in [(1280.0, true), (1000.0, false)] {
+            let mut harness = Harness::with_size(egui::vec2(width, 650.0));
+            harness.set_look(look);
+            let (tab, id) = harness.book_covers();
+            select(&mut harness, tab, id, (0, 1));
+            expect(&mut harness, look, "Data");
+            let selected = harness
+                .painted
+                .iter()
+                .any(|(text, _)| text == "1 row selected");
+            assert_eq!(selected, kept, "{} at {width}", look.name);
+            assert!(
+                harness
+                    .painted
+                    .iter()
+                    .any(|(text, _)| text.starts_with("Query")),
+                "{} at {width}",
+                look.name
+            );
+        }
+    }
+}
+
+/// The pieces of text in the window's last `bar` points that overlap each
+/// other or run past the window's edge, the pill counted as one piece.
+fn overlaps(harness: &Harness, bar: f32) -> Vec<(String, String)> {
+    let top = harness.size.y - bar;
+    let foot = harness.size.y - 40.0;
+    let selection = harness.app.palette.selection;
+    let pill = harness
+        .fills
+        .iter()
+        .find(|(rect, color)| *color == selection && rect.top() >= foot && rect.height() <= 20.5)
+        .map(|(rect, _)| *rect);
+    let mut pieces: Vec<(String, Rect)> = harness
+        .text_rects
+        .iter()
+        .filter(|(text, rect)| rect.top() >= top - 1.0 && !text.trim().is_empty())
+        .filter(|(_, rect)| pill.is_none_or(|pill| !pill.contains_rect(*rect)))
+        .cloned()
+        .collect();
+    pieces.extend(pill.map(|pill| ("pill".to_string(), pill)));
+    let mut found = Vec::new();
+    for (at, (a, a_rect)) in pieces.iter().enumerate() {
+        for (b, b_rect) in &pieces[at + 1..] {
+            let both = a_rect.intersect(*b_rect);
+            if both.width() > 1.0 && both.height() > 1.0 {
+                found.push((a.clone(), b.clone()));
+            }
+        }
+        if a_rect.right() > harness.size.x + 0.5 {
+            found.push((a.clone(), "the window's edge".to_string()));
+        }
+    }
+    found
+}
+
+/// A read-only table whose page has more rows and no order by key, with a
+/// filter and a row selected: every note the footer has. From the
+/// narrowest window up, with the row panel shut and open, nothing in the
+/// footer overlaps.
+#[test]
+fn nothing_in_the_tables_footer_overlaps() {
+    for look in DESKTOP {
+        for panel in [false, true] {
+            let mut harness = Harness::with_size(egui::vec2(1400.0, 650.0));
+            harness.set_look(look);
+            let (tab, id) = harness.book_covers();
+            {
+                let workspace = harness.app.workspace_mut(tab).unwrap();
+                workspace.pane = Pane::Grid;
+                workspace.access = tabletist_db::Access::ReadOnly;
+                let object = workspace.object_tab_mut(id).unwrap();
+                object.query.raw_where = Some("id > 0".into());
+                let page = object.rows.value.as_mut().unwrap();
+                page.has_more = true;
+                page.ordered_by_key = false;
+            }
+            select(&mut harness, tab, id, (0, 1));
+            if panel {
+                harness.app.apply(Action::ToggleRowPanel(tab));
+            }
+            for width in (720..=1400).step_by(40) {
+                harness.size = egui::vec2(width as f32, 650.0);
+                harness.settle();
+                let found = overlaps(&harness, 33.0);
+                assert!(
+                    found.is_empty(),
+                    "{} at {width}, panel {panel}: {found:?}",
+                    look.name
+                );
+            }
+        }
+    }
+}
+
+/// A dialog takes the pill away; closing it brings back the one before.
+#[test]
+fn a_dialog_takes_the_pill_away() {
+    for look in DESKTOP {
+        let (mut harness, _) = authors(look);
+        reach(&mut harness, "Rows", Role::Group);
+        expect(&mut harness, look, "Data");
+        super::tests::type_key(&mut harness, Key::Questionmark, "?");
+        assert!(harness.app.dialog.is_some(), "{}", look.name);
+        assert_eq!(pill(&harness), None, "{}", look.name);
+        harness.press(Key::Escape, Modifiers::NONE);
+        assert!(harness.app.dialog.is_none(), "{}", look.name);
+        expect(&mut harness, look, "Data");
+    }
+}
+
+/// The terminal look names the pane's keys on its status line instead:
+/// it draws no pill.
+#[test]
+fn the_terminal_look_draws_no_pill() {
+    let (mut harness, _, _) = covers_in(Look::omarchy());
+    harness.settle();
+    assert_eq!(pill(&harness), None);
+}
diff --git a/src/ui/mod.rs b/src/ui/mod.rs
--- a/src/ui/mod.rs
+++ b/src/ui/mod.rs
@@ -109,6 +109,8 @@
 #[cfg(test)]
 mod key_picker_tests;
 pub(crate) mod key_search;
+#[cfg(test)]
+mod keyboard_pane_tests;
 #[cfg(test)]
 mod keyboard_tests;
 pub mod keys;
```

The pill is read from what the frame painted: a fill of the palette's
`selection` at most 20.5 pt high in the window's last 40 pt, and the text
inside it. The grid is the group named Rows; the Data/Structure/DDL
switch has a tab of the same name, so `reach` takes a role.

- [ ] **Step 2: Run them and watch them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib keyboard_pane_tests`

Expected: every test but the terminal look's fails. Each fails with "…
expected, None shown", except `nothing_in_the_tables_footer_overlaps`,
which lists what overlaps (at 720 pt: Filtered and Count over "1 row
selected · read-only"):

```text
test ui::keyboard_pane_tests::a_cell_being_edited_counts_as_the_rows ... FAILED
test ui::keyboard_pane_tests::a_dialog_takes_the_pill_away ... FAILED
test ui::keyboard_pane_tests::a_narrow_footer_keeps_the_pill_and_drops_the_selection_first ... FAILED
test ui::keyboard_pane_tests::f6_and_a_click_name_the_same_pane ... FAILED
test ui::keyboard_pane_tests::nothing_in_the_tables_footer_overlaps ... FAILED
test ui::keyboard_pane_tests::on_a_control_the_pill_names_where_the_shortcuts_go ... FAILED
test ui::keyboard_pane_tests::the_row_panel_is_named_while_its_fields_have_the_keyboard ... FAILED
test ui::keyboard_pane_tests::the_structure_view_is_named ... FAILED
test ui::keyboard_pane_tests::the_terminal_look_draws_no_pill ... ok
test result: FAILED. 1 passed; 8 failed; 0 ignored; 0 measured; N filtered out
```

- [ ] **Step 3: The rule, the pill and the footer**

```diff
diff --git a/src/ui/data_view.rs b/src/ui/data_view.rs
--- a/src/ui/data_view.rs
+++ b/src/ui/data_view.rs
@@ -1262,6 +1262,9 @@
     } else {
         None
     };
+    // The pane the shortcuts reach leads the bar.
+    let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace)
+        .map(|named| named.word().say(locale).into_owned());
     let mut actions = Vec::new();
     egui::Panel::bottom(Id::new(("object-footer", tab.0, object_tab.0)))
         .exact_size(33.0)
@@ -1281,6 +1284,11 @@
             ui.add_space(1.0);
             ui.horizontal_centered(|ui| {
                 ui.spacing_mut().item_spacing.x = 16.0;
+                // Whether the right end keeps what is selected and the time.
+                let (mut keep_state, mut keep_timing) = (true, true);
+                if let Some(named) = &named {
+                    widgets::pane_pill(ui, named, &look, &palette);
+                }
                 if view == ObjectView::Data {
                     let range = range
                         .clone()
@@ -1317,23 +1325,46 @@
                     }
                     ui.spacing_mut().item_spacing.x = 16.0;
                     ui.add_space(14.0);
+                    let width =
+                        |text: &str| widgets::secondary(&look).width(ui.ctx(), look.faces, text);
+                    // A state with nothing to say takes no room.
+                    let state_width = if state.is_empty() {
+                        0.0
+                    } else {
+                        width(&state) + 16.0
+                    };
+                    let timing_width = timing.as_ref().map_or(0.0, |query| 16.0 + width(query));
+                    // The notes the left side draws after the columns.
+                    let notes = [
+                        filtered.then(|| gettext(locale, "Filtered")),
+                        if counting {
+                            Some(gettext(locale, "Counting…"))
+                        } else {
+                            can_count.then(|| gettext(locale, "Count"))
+                        },
+                        unordered.then(|| gettext(locale, "Unordered")),
+                    ];
+                    let notes_width = notes
+                        .iter()
+                        .flatten()
+                        .map(|note| width(note) + 16.0)
+                        .sum::<f32>();
+                    // Where the room runs out the right end gives way: what
+                    // is selected first, then the time.
+                    let room = ui.available_width() - notes_width;
+                    keep_timing = timing_width <= room;
+                    keep_state = keep_timing && state_width + timing_width <= room;
+                    let taken = [(keep_state, state_width), (keep_timing, timing_width)]
+                        .iter()
+                        .filter(|(kept, _)| *kept)
+                        .map(|(_, width)| width)
+                        .sum::<f32>();
                     // The columns in view, where the footer has the room: what
                     // its right end says comes first.
-                    if let Some(columns) = &columns {
-                        let width = |text: &str| {
-                            widgets::secondary(&look).width(ui.ctx(), look.faces, text)
-                        };
-                        let query = timing.as_ref();
-                        // A state with nothing to say takes no room.
-                        let state_width = if state.is_empty() {
-                            0.0
-                        } else {
-                            width(&state) + 16.0
-                        };
-                        let taken = state_width + query.map_or(0.0, |query| 16.0 + width(query));
-                        if ui.available_width() >= width(columns) + 16.0 + taken {
-                            note(ui, columns, status, &look);
-                        }
+                    if let Some(columns) = &columns
+                        && room >= width(columns) + 16.0 + taken
+                    {
+                        note(ui, columns, status, &look);
                     }
                     if filtered {
                         note(ui, &gettext(locale, "Filtered"), palette.accent, &look)
@@ -1387,10 +1418,10 @@
                             actions.push(Action::CancelQuery(tab));
                         }
                         ui.spinner();
-                    } else if let Some(timing) = &timing {
+                    } else if let Some(timing) = timing.as_ref().filter(|_| keep_timing) {
                         note(ui, timing, status, &look);
                     }
-                    if !state.is_empty() {
+                    if !state.is_empty() && keep_state {
                         note(ui, &state, status, &look);
                     }
                 });
diff --git a/src/ui/focus.rs b/src/ui/focus.rs
--- a/src/ui/focus.rs
+++ b/src/ui/focus.rs
@@ -117,6 +117,56 @@
     before: Vec<(Region, Rect)>,
     /// The region asked for, and in which frame.
     wanted: Option<(Region, u64)>,
+    /// The region the keyboard was in once the frame before was drawn.
+    focused: Option<Region>,
+}
+
+/// The region of `regions` round `at`: the smallest one.
+fn round(regions: &[(Region, Rect)], at: egui::Pos2) -> Option<Region> {
+    regions
+        .iter()
+        .filter(|(_, rect)| rect.contains(at))
+        .min_by(|(_, a), (_, b)| a.area().total_cmp(&b.area()))
+        .map(|(region, _)| *region)
+}
+
+/// Where the widget that has the keyboard is: the middle of it, as this
+/// frame or the one before laid it out. (Not its response: working one
+/// out reads the frame's clicks, and a click elsewhere takes the widget's
+/// focus away.)
+fn focused_at(ctx: &egui::Context) -> Option<egui::Pos2> {
+    let id = ctx.memory(|memory| memory.focused())?;
+    ctx.viewport(|viewport| {
+        let widgets = [&viewport.this_pass.widgets, &viewport.prev_pass.widgets];
+        widgets
+            .into_iter()
+            .filter_map(|widgets| widgets.get(id))
+            .map(|widget| widget.rect)
+            .find(|rect| rect.is_positive() && rect.is_finite())
+    })
+    .map(|rect| rect.center())
+}
+
+/// The region the keyboard is in, as F6 counts from it: the smallest one
+/// round the widget that has it, as the frame before ended. None with the
+/// keyboard nowhere, or outside every region.
+pub fn focused_region(ctx: &egui::Context) -> Option<Region> {
+    ctx.data(|data| data.get_temp::<Regions>(regions_id()))
+        .and_then(|regions| regions.focused)
+}
+
+/// Notes, once the frame is drawn, the region the keyboard is in, for
+/// [`focused_region`]: a change asks for a frame that shows it.
+fn note_region(ctx: &egui::Context) {
+    let at = focused_at(ctx);
+    let changed = ctx.data_mut(|data| {
+        let regions: &mut Regions = data.get_temp_mut_or_default(regions_id());
+        let now = at.and_then(|at| round(&regions.drawn, at));
+        std::mem::replace(&mut regions.focused, now) != now
+    });
+    if changed {
+        ctx.request_repaint();
+    }
 }
 
 /// Says where `region` is this frame, so F6 can step to it and from it.
@@ -186,10 +236,7 @@
     from: Option<Region>,
     wrap: bool,
 ) -> bool {
-    let at = ctx
-        .memory(|memory| memory.focused())
-        .and_then(|id| ctx.read_response(id))
-        .map(|response| response.rect.center());
+    let at = focused_at(ctx);
     let now = ctx.cumulative_frame_nr();
     let asked = ctx.data_mut(|data| {
         let regions: &mut Regions = data.get_temp_mut_or_default(regions_id());
@@ -201,17 +248,7 @@
             .collect();
         stops.sort();
         stops.dedup();
-        // The region the keyboard is in: the smallest one round it.
-        let current = at
-            .and_then(|at| {
-                regions
-                    .before
-                    .iter()
-                    .filter(|(_, rect)| rect.contains(at))
-                    .min_by(|(_, a), (_, b)| a.area().total_cmp(&b.area()))
-                    .map(|(region, _)| *region)
-            })
-            .or(from);
+        let current = at.and_then(|at| round(&regions.before, at)).or(from);
         let outside =
             current.is_some_and(|current| among.is_some_and(|among| !among.contains(&current)));
         if outside && !wrap {
@@ -433,6 +470,13 @@
     }
 }
 
+/// Whether a dialog has the keyboard this frame, as [`dialog`] was told
+/// before anything was drawn.
+pub fn dialog_open(ctx: &egui::Context) -> bool {
+    ctx.data(|data| data.get_temp::<Behind>(behind_id()))
+        .is_some_and(|behind| behind.open)
+}
+
 /// Whether focus is shown: the keyboard was used last, not the pointer.
 pub fn visible(ctx: &egui::Context) -> bool {
     ctx.data(|data| data.get_temp(visible_id()))
@@ -479,9 +523,10 @@
     }
 }
 
-/// Draws the ring of whatever has the keyboard. Call once the frame's
-/// widgets are drawn.
+/// Draws the ring of whatever has the keyboard, and notes the region it
+/// is in. Call once the frame's widgets are drawn.
 pub fn paint(ctx: &egui::Context, look: &Look, palette: &Palette) {
+    note_region(ctx);
     let Some(id) = ctx.memory(|memory| memory.focused()) else {
         return;
     };
diff --git a/src/ui/pane_hints.rs b/src/ui/pane_hints.rs
--- a/src/ui/pane_hints.rs
+++ b/src/ui/pane_hints.rs
@@ -1,11 +1,12 @@
-//! The terminal look's status line names the keys of the pane that has
-//! the keyboard: the tree's, its filter field's, the row panel's. The
-//! grid's, a SQL editor's and the views' sets are drawn by the line itself,
-//! with the pane keys added where they move.
+//! The pane that has the keyboard, as the status bars show it. The
+//! terminal look's status line names that pane's keys: the tree's, its
+//! filter field's, the row panel's (the grid's, a SQL editor's and the
+//! views' sets are drawn by the line itself, with the pane keys added where
+//! they move). The other looks' status bars name the pane itself.
 
 use crate::i18n::{Locale, Msgid, gettext, msgid, pmsgid};
 use crate::keymap::{Command, Keymap, Layout, Scope, Written};
-use crate::model::{ConnTabId, Pane, Workspace};
+use crate::model::{ConnTabId, ObjectView, Pane, Workspace};
 use crate::ui::focus::{self, Region};
 use crate::ui::widgets::Hint;
 
@@ -43,6 +44,96 @@
             return Self::Tree;
         }
         Self::View
+    }
+}
+
+/// The pane a desktop look's status bar names: the one the app's shortcuts
+/// reach, read as [`Held`] reads it, then by the view in front.
+#[derive(Clone, Copy, Debug, PartialEq, Eq)]
+pub enum Named {
+    /// The tree, or the filter field above it.
+    Tables,
+    /// A table's rows.
+    Data,
+    Structure,
+    Ddl,
+    /// A SQL editor's script, or the editor with no result grid to show.
+    SqlEditor,
+    /// The result grid under a SQL editor's script.
+    Results,
+    /// A field of the row panel.
+    RowPanel,
+    Agents,
+    /// The start screen: no tab open.
+    Start,
+}
+
+impl Named {
+    /// The pane of `workspace`, the connection tab `tab`, that has the
+    /// keyboard, or that the shortcuts reach from the control that has it.
+    /// None while a dialog has the keyboard, and in the History tab (which
+    /// has no status bar to ask) unless the tree has the keys.
+    pub fn of(ctx: &egui::Context, tab: ConnTabId, workspace: &Workspace) -> Option<Self> {
+        if focus::dialog_open(ctx) {
+            return None;
+        }
+        // The start screen's search and rows take the keyboard from the
+        // tree without taking its keys.
+        if workspace.on_start() && focus::focused_region(ctx) == Some(Region::Start) {
+            return Some(Self::Start);
+        }
+        match Held::of(ctx, tab, workspace) {
+            Held::Filter | Held::Tree => return Some(Self::Tables),
+            Held::Panel => return Some(Self::RowPanel),
+            Held::View => {}
+        }
+        let sql = workspace.active_sql_tab();
+        let script = sql.map(|sql| crate::ui::sql_text::editor_id(tab, sql.id));
+        if script.is_some_and(|script| ctx.memory(|memory| memory.has_focus(script))) {
+            return Some(Self::SqlEditor);
+        }
+        // A text field in the view's own region names the view: the DDL
+        // text takes the keyboard without taking the tree's keys.
+        let in_view = focus::focused_region(ctx) == Some(Region::Grid);
+        if workspace.pane == Pane::Tree && !in_view {
+            return Some(Self::Tables);
+        }
+        if let Some(sql) = sql {
+            return Some(if crate::ui::keys::shows_grid(sql) {
+                Self::Results
+            } else {
+                Self::SqlEditor
+            });
+        }
+        if workspace.agents_in_front() {
+            return Some(Self::Agents);
+        }
+        if workspace.history_in_front() {
+            return None;
+        }
+        Some(
+            match workspace.active_object_tab().map(|object| object.view) {
+                Some(ObjectView::Data) => Self::Data,
+                Some(ObjectView::Structure) => Self::Structure,
+                Some(ObjectView::Ddl) => Self::Ddl,
+                None => Self::Start,
+            },
+        )
+    }
+
+    /// The pane's name, as the screen shows it.
+    pub fn word(self) -> Msgid {
+        match self {
+            Self::Tables => msgid("Tables"),
+            Self::Data => msgid("Data"),
+            Self::Structure => msgid("Structure"),
+            Self::Ddl => msgid("DDL"),
+            Self::SqlEditor => msgid("SQL editor"),
+            Self::Results => msgid("Results"),
+            Self::RowPanel => msgid("Row panel"),
+            Self::Agents => msgid("Agents"),
+            Self::Start => msgid("Start"),
+        }
     }
 }
 
diff --git a/src/ui/widgets.rs b/src/ui/widgets.rs
--- a/src/ui/widgets.rs
+++ b/src/ui/widgets.rs
@@ -814,6 +814,45 @@
         laid.galley.text(),
     );
     width
+}
+
+/// How tall the pill is that names the pane with the keyboard.
+const PILL_HEIGHT: f32 = 20.0;
+/// How far its word stands in from its ends.
+const PILL_SIDE: f32 = 8.0;
+
+/// The pill's word, laid out: the accent's strong tone.
+fn pill_word(ui: &Ui, word: &str, look: &Look, palette: &Palette) -> crate::typography::Laid {
+    Text::one(look, TextRole::Tag, word, palette.accent_hover).layout(ui.ctx())
+}
+
+/// How wide the pill naming `word` is.
+pub fn pane_pill_width(ui: &Ui, word: &str, look: &Look, palette: &Palette) -> f32 {
+    pill_word(ui, word, look, palette).width() + 2.0 * PILL_SIDE
+}
+
+/// The pill at a status bar's left end that names the pane with the
+/// keyboard: `word` on the accent's soft tone, its left end at `x`,
+/// centred on `y`. Returns its width.
+pub fn paint_pane_pill(ui: &Ui, x: f32, y: f32, word: &str, look: &Look, palette: &Palette) -> f32 {
+    let laid = pill_word(ui, word, look, palette);
+    let width = laid.width() + 2.0 * PILL_SIDE;
+    let rect = Rect::from_min_size(
+        egui::pos2(x, y - PILL_HEIGHT / 2.0),
+        vec2(width, PILL_HEIGHT),
+    );
+    // As round as the look's controls, and no rounder than a chip.
+    let radius = f32::from(look.radius.min(6));
+    ui.painter().rect_filled(rect, radius, palette.selection);
+    laid.paint_left(ui.painter(), x + PILL_SIDE, rect.center().y);
+    width
+}
+
+/// [`paint_pane_pill`], laid out as the next item of `ui`'s row.
+pub fn pane_pill(ui: &mut Ui, word: &str, look: &Look, palette: &Palette) {
+    let width = pane_pill_width(ui, word, look, palette);
+    let (rect, _) = ui.allocate_exact_size(vec2(width, PILL_HEIGHT), Sense::hover());
+    paint_pane_pill(ui, rect.left(), rect.center().y, word, look, palette);
 }
 
 /// The width of `text` laid out.
```

- [ ] **Step 4: The new name in the catalogs**

Run `assets/i18n/update.sh`. It adds `src/ui/pane_hints.rs` to the
references of Tables, Data, Structure, DDL, SQL editor, Results, Agents
and Start, and the new message "Row panel", untranslated. It also moves
two blocks, which is expected: "Start" now sits with the `pane_hints.rs`
messages, and "Filtered", "Count" and "Unordered" come before "{key}
edits the filter", since `data_view.rs` now names them earlier. Give it the
catalogs' own words for the row panel:

`assets/i18n/ru.po`:

```po
#: src/ui/pane_hints.rs
msgid "Row panel"
msgstr "Панель строки"
```

`assets/i18n/pt-BR.po` (pt-BR's native review is still open; this joins it):

```po
#: src/ui/pane_hints.rs
msgid "Row panel"
msgstr "Painel da linha"
```

Then `assets/i18n/update.sh --check` prints "2467 translated messages."
for each catalog and exits 0.

- [ ] **Step 5: Run the tests, then the checks**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib keyboard_pane_tests`
Expected: `test result: ok. 9 passed; 0 failed`.

Then the four checks of AGENTS.md:

```bash
~/.cargo/bin/cargo fmt --all --check
~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
~/.cargo/bin/cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' ~/.cargo/bin/cargo doc --locked --workspace --no-deps
```

Expected: all clean.

- [ ] **Step 6: Commit**

```bash
git add src/ui/keyboard_pane_tests.rs src/ui/mod.rs src/ui/focus.rs src/ui/pane_hints.rs src/ui/widgets.rs src/ui/data_view.rs assets/i18n/tabletist.pot assets/i18n/ru.po assets/i18n/pt-BR.po
git commit -m "Name the pane that has the keyboard on the table's status bar (#378)"
```

## Task 2: The other status bars, and the website

**Files:** `src/ui/keyboard_pane_tests.rs`, `src/ui/ddl.rs`,
`src/ui/workspace.rs`, `src/ui/sql_editor.rs`, `src/ui/agents.rs`,
`src/ui/start.rs`, `docs/_guide/macos.md`,
`docs/_reference/keyboard-shortcuts.md`.

- [ ] **Step 1: Write the failing tests**

```diff
diff --git a/src/ui/keyboard_pane_tests.rs b/src/ui/keyboard_pane_tests.rs
--- a/src/ui/keyboard_pane_tests.rs
+++ b/src/ui/keyboard_pane_tests.rs
@@ -4,10 +4,11 @@
 
 use egui::accesskit::Role;
 use egui::{Key, Modifiers, Rect};
-use tabletist_db::{ObjectKind, ObjectRef};
-
-use super::ddl_tests::set_view;
+use tabletist_db::{Driver, ObjectKind, ObjectRef};
+
+use super::ddl_tests::{ddl_view, set_view};
 use super::insert_audit_tests::{covers_in, select};
+use super::pane_keys_tests::ran;
 use crate::model::{Action, ConnTabId, ObjectView, Pane};
 use crate::testing::{Harness, bookshop_objects, fixture_connection};
 use crate::theme::Look;
@@ -88,6 +89,16 @@
         assert!(seen.len() <= 12, "{name} not reached: {seen:?}");
         harness.press(Key::F6, Modifiers::NONE);
         seen.push(focused(harness));
+    }
+}
+
+/// Steps with F6 until the pill says `word`.
+fn walk_to(harness: &mut Harness, word: &str) {
+    let mut seen = vec![pill(harness)];
+    while !shows(harness, word) {
+        assert!(seen.len() <= 12, "{word} not reached: {seen:?}");
+        harness.press(Key::F6, Modifiers::NONE);
+        seen.push(pill(harness));
     }
 }
 
@@ -328,3 +339,106 @@
     harness.settle();
     assert_eq!(pill(&harness), None);
 }
+
+/// The DDL view names itself on its own footer, and again once F6 brings
+/// the keyboard from the tree to its text, which takes no keys from the
+/// tree.
+#[test]
+fn the_ddl_view_is_named() {
+    for look in DESKTOP {
+        let (mut harness, _, _) = ddl_view(look, Driver::Postgres);
+        expect(&mut harness, look, "DDL");
+        reach(&mut harness, "Objects", Role::Tree);
+        expect(&mut harness, look, "Tables");
+        reach(&mut harness, "DDL of book_covers", Role::MultilineTextInput);
+        expect(&mut harness, look, "DDL");
+    }
+}
+
+/// A SQL editor's script is named while it has the keyboard, and its
+/// result grid once F6 brings the keyboard there.
+#[test]
+fn the_script_and_its_results_are_named() {
+    for look in DESKTOP {
+        let (mut harness, _, _) = ran(look, "select * from book_covers");
+        expect(&mut harness, look, "SQL editor");
+        walk_to(&mut harness, "Results");
+    }
+}
+
+/// The Agents tab names itself once shown, and the tree once it takes the
+/// keys back.
+#[test]
+fn the_agents_tab_is_named() {
+    for look in DESKTOP {
+        let mut harness = Harness::new();
+        harness.set_look(look);
+        let tab = harness.connect_with(fixture_connection(), bookshop_objects());
+        harness.app.apply(Action::ShowAgents(tab));
+        expect(&mut harness, look, "Agents");
+        reach(&mut harness, "Objects", Role::Tree);
+        expect(&mut harness, look, "Tables");
+    }
+}
+
+/// The start screen names itself while its search or a row of it has the
+/// keyboard, and the tree while the tree has it.
+#[test]
+fn the_start_screen_is_named() {
+    for look in DESKTOP {
+        let mut harness = Harness::new();
+        harness.set_look(look);
+        harness.connect_with(fixture_connection(), bookshop_objects());
+        reach(&mut harness, "Objects", Role::Tree);
+        expect(&mut harness, look, "Tables");
+        walk_to(&mut harness, "Start");
+        reach(&mut harness, "Objects", Role::Tree);
+        expect(&mut harness, look, "Tables");
+    }
+}
+
+/// Every other desktop status bar, from the narrowest window up, in every
+/// language: nothing in it overlaps or runs past the window's edge. Their
+/// right ends give way where the room runs out.
+#[test]
+fn nothing_in_the_other_bars_overlaps() {
+    let languages = [
+        crate::i18n::Locale::English,
+        crate::i18n::Locale::Russian,
+        crate::i18n::Locale::BrazilianPortuguese,
+    ];
+    for look in DESKTOP {
+        for locale in languages {
+            let mut bars: Vec<(&str, Harness, f32)> = Vec::new();
+            for driver in [Driver::Postgres, Driver::Sqlite] {
+                let (harness, _, _) = ddl_view(look, driver);
+                bars.push(("DDL", harness, 36.0));
+            }
+            let (harness, _, _) = ran(look, "select * from book_covers");
+            bars.push(("SQL editor", harness, 33.0));
+            let mut harness = Harness::new();
+            harness.set_look(look);
+            let tab = harness.connect_with(fixture_connection(), bookshop_objects());
+            let mut agents = Harness::new();
+            agents.set_look(look);
+            let agents_tab = agents.connect_with(fixture_connection(), bookshop_objects());
+            agents.app.apply(Action::ShowAgents(agents_tab));
+            bars.push(("Agents", agents, 33.0));
+            assert!(harness.app.workspace(tab).unwrap().on_start());
+            bars.push(("Start", harness, 32.0));
+            for (bar, mut harness, height) in bars {
+                harness.app.locale = locale;
+                for width in (720..=1400).step_by(40) {
+                    harness.size = egui::vec2(width as f32, 650.0);
+                    harness.settle();
+                    let found = overlaps(&harness, height);
+                    assert!(
+                        found.is_empty(),
+                        "{bar}, {} in {locale:?} at {width}: {found:?}",
+                        look.name
+                    );
+                }
+            }
+        }
+    }
+}
```

- [ ] **Step 2: Run them and watch them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib keyboard_pane_tests`

Expected: four of the five new tests fail with "… expected, None shown"
(the start screen's first: it asks for Tables before Start), and
`nothing_in_the_other_bars_overlaps` with what runs past the window's
edge at 720 pt; Task 1's pass:

```text
test ui::keyboard_pane_tests::a_cell_being_edited_counts_as_the_rows ... ok
test ui::keyboard_pane_tests::a_dialog_takes_the_pill_away ... ok
test ui::keyboard_pane_tests::a_narrow_footer_keeps_the_pill_and_drops_the_selection_first ... ok
test ui::keyboard_pane_tests::f6_and_a_click_name_the_same_pane ... ok
test ui::keyboard_pane_tests::nothing_in_the_other_bars_overlaps ... FAILED
test ui::keyboard_pane_tests::nothing_in_the_tables_footer_overlaps ... ok
test ui::keyboard_pane_tests::on_a_control_the_pill_names_where_the_shortcuts_go ... ok
test ui::keyboard_pane_tests::the_agents_tab_is_named ... FAILED
test ui::keyboard_pane_tests::the_ddl_view_is_named ... FAILED
test ui::keyboard_pane_tests::the_row_panel_is_named_while_its_fields_have_the_keyboard ... ok
test ui::keyboard_pane_tests::the_script_and_its_results_are_named ... FAILED
test ui::keyboard_pane_tests::the_start_screen_is_named ... FAILED
test ui::keyboard_pane_tests::the_structure_view_is_named ... ok
test ui::keyboard_pane_tests::the_terminal_look_draws_no_pill ... ok
test result: FAILED. 9 passed; 5 failed; 0 ignored; 0 measured; N filtered out
```

- [ ] **Step 3: The four bars and the pages**

```diff
diff --git a/docs/_guide/macos.md b/docs/_guide/macos.md
--- a/docs/_guide/macos.md
+++ b/docs/_guide/macos.md
@@ -90,6 +90,11 @@
 Keys written with Ctrl are the Control key, not Cmd. Backspace is the key
 a Mac keyboard labels Delete.
 
+The left end of the status bar names the part of the window your keys go
+to: Tables, Data, Structure, DDL, SQL editor, Results, Row panel, Agents or
+Start. It follows a click, F6 or a key alike, and shows nothing while a
+dialog is open.
+
 These are the defaults. **Settings › Keyboard** changes any key that is
 not dimmed there:
 [Changing a key]({% link _reference/keyboard-shortcuts.md %}#changing-a-key).
diff --git a/docs/_reference/keyboard-shortcuts.md b/docs/_reference/keyboard-shortcuts.md
--- a/docs/_reference/keyboard-shortcuts.md
+++ b/docs/_reference/keyboard-shortcuts.md
@@ -17,6 +17,12 @@
 
 In this page, **Mod** is Cmd on macOS and Ctrl on Windows and Linux. Keys
 written with Ctrl are Ctrl on every system.
+
+The left end of the status bar names the part of the window that takes a
+shortcut now: Tables, Data, Structure, DDL, SQL editor, Results, Row panel,
+Agents or Start. It says the same after a click, F6 or a key, and shows
+nothing while a dialog is open. The Omarchy look names that part's keys on
+its status line instead.
 
 The same keys are written out for one system in
 [Tabletist on macOS]({% link _guide/macos.md %}#the-keyboard) and
diff --git a/src/ui/agents.rs b/src/ui/agents.rs
--- a/src/ui/agents.rs
+++ b/src/ui/agents.rs
@@ -251,7 +251,13 @@
             widgets::announce(ui, full, &format!("{said} · {access}"));
         });
     if !look.terminal {
-        status_bar(ui, tab, (&here, &show_key), (&look, &palette, locale));
+        let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace);
+        status_bar(
+            ui,
+            (tab, named),
+            (&here, &show_key),
+            (&look, &palette, locale),
+        );
     }
     egui::CentralPanel::default()
         .frame(Frame::new().fill(palette.window))
@@ -407,11 +413,11 @@
     actions
 }
 
-/// The macOS look's status bar: who is here, the server, and the key that
-/// shows the tab.
+/// The desktop looks' status bar: the pane the shortcuts reach (`named`),
+/// who is here, the server, and the key that shows the tab.
 fn status_bar(
     ui: &mut egui::Ui,
-    tab: ConnTabId,
+    (tab, named): (ConnTabId, Option<super::pane_hints::Named>),
     (here, key): (&AgentsHere, &crate::keymap::Written),
     (look, palette, locale): (&Look, &Palette, crate::i18n::Locale),
 ) {
@@ -442,19 +448,19 @@
             let status = palette.secondary.lerp_to_gamma(palette.dim, 0.5);
             let role = widgets::secondary(look);
             let left = format!("{people} · {server}");
-            widgets::paint_text(
-                ui,
-                full.left() + 16.0,
-                full.center().y,
-                Text::one(look, role, &left, status),
-            );
+            let mut x = full.left() + 16.0;
+            if let Some(named) = named {
+                let word = named.word().say(locale);
+                x += widgets::paint_pane_pill(ui, x, full.center().y, &word, look, palette) + 16.0;
+            }
+            x += widgets::paint_text(ui, x, full.center().y, Text::one(look, role, &left, status));
             widgets::announce(ui, full, &left);
+            // The key that shows the tab, where it has the room.
             let laid = Text::one(look, role, &shows, status).layout(ui.ctx());
-            laid.paint_left(
-                ui.painter(),
-                full.right() - 16.0 - laid.width(),
-                full.center().y,
-            );
+            let at = full.right() - 16.0 - laid.width();
+            if x + 16.0 <= at {
+                laid.paint_left(ui.painter(), at, full.center().y);
+            }
         });
 }
 
diff --git a/src/ui/ddl.rs b/src/ui/ddl.rs
--- a/src/ui/ddl.rs
+++ b/src/ui/ddl.rs
@@ -22,6 +22,7 @@
 use crate::style::Icon;
 use crate::theme::{self, Look, Palette};
 use crate::typography::{Text, TextRole};
+use crate::ui::pane_hints::Named;
 use crate::ui::{Paint, focus, sql_text, states, widgets};
 
 /// The text's role, and its line numbers': the SQL editor's.
@@ -919,9 +920,16 @@
     }
 }
 
-/// The macOS footer of the DDL view: how many lines and whose, what the
-/// text leaves out, and how to copy part of it.
-pub fn footer(ui: &mut egui::Ui, paint: Paint, tab: ConnTabId, object: &ObjectTab, driver: Driver) {
+/// The desktop looks' footer of the DDL view: the pane the shortcuts
+/// reach (`named`), how many lines and whose, what the text leaves out
+/// (where it has the room), and how to copy part of it.
+pub fn footer(
+    ui: &mut egui::Ui,
+    paint: Paint,
+    tab: ConnTabId,
+    (object, driver): (&ObjectTab, Driver),
+    named: Option<Named>,
+) {
     let Paint {
         locale,
         palette,
@@ -942,19 +950,27 @@
         .show(ui, |ui| {
             let rect = ui.max_rect();
             widgets::hline(ui, rect.x_range(), rect.top() + 0.5, palette.surface_hover);
+            let center = rect.center().y;
+            let mut x = rect.left() + 24.0;
+            // The pane the shortcuts reach leads the bar.
+            if let Some(named) = named {
+                let word = named.word().say(locale);
+                x += widgets::paint_pane_pill(ui, x, center, &word, &look, &palette) + 16.0;
+            }
             let Some(lines) = lines else {
                 return;
             };
-            let center = rect.center().y;
             let role = widgets::secondary(&look);
             let count = crate::i18n::ngettext(locale, "{n} line", "{n} lines", lines)
                 .replace("{n}", &crate::i18n::number(locale, lines));
             let count = format!("{count} · {}", engine(driver));
-            let mut x = rect.left() + 24.0;
             x += widgets::paint_label(ui, x, center, Text::one(&look, role, &count, palette.dim));
+            // What the definition leaves out, where it has the room.
             if let Some(left_out) = left_out(driver, locale) {
-                let said = Text::one(&look, role, &left_out, palette.dim);
-                x += 12.0 + widgets::paint_label(ui, x + 12.0, center, said);
+                let said = || Text::one(&look, role, &left_out, palette.dim);
+                if x + 12.0 + widgets::measure(ui, said()) <= rect.right() - 24.0 {
+                    x += 12.0 + widgets::paint_label(ui, x + 12.0, center, said());
+                }
             }
             // Where there is room for it after the rest.
             let hint = gettext(locale, "Select text to copy part of it");
diff --git a/src/ui/sql_editor.rs b/src/ui/sql_editor.rs
--- a/src/ui/sql_editor.rs
+++ b/src/ui/sql_editor.rs
@@ -1291,6 +1291,9 @@
     let mode = vim_mode(ui.ctx(), &look, tab, workspace, settings)
         .and_then(crate::vim::Mode::label)
         .map(|label| label.say(locale).into_owned());
+    // And before it, the pane the shortcuts reach.
+    let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace)
+        .map(|named| named.word().say(locale).into_owned());
     egui::Panel::bottom(Id::new(("sql-footer", tab.0, id.0)))
         .exact_size(33.0)
         .resizable(false)
@@ -1304,6 +1307,9 @@
             let status = palette.secondary.lerp_to_gamma(palette.dim, 0.5);
             let role = widgets::secondary(&look);
             let width = |text: &str| role.width(ui.ctx(), look.faces, text);
+            let pill = named.as_deref().map_or(0.0, |named| {
+                widgets::pane_pill_width(ui, named, &look, &palette) + 16.0
+            });
             // 20 in from the ends, everything 16 apart. What gives way as
             // the room runs out: the transaction, the server, the result.
             let (left, right, gap) = (rect.left() + 20.0, rect.right() - 20.0, 16.0);
@@ -1323,6 +1329,7 @@
                     .chain(mode.as_deref())
                     .map(|text| width(text) + gap)
                     .sum::<f32>()
+                    + pill
                     + width(&cursor)
             };
             let keep = (0..=3)
@@ -1340,6 +1347,9 @@
                 x -= gap;
             }
             let mut x = left;
+            if let Some(named) = &named {
+                x += widgets::paint_pane_pill(ui, x, center, named, &look, &palette) + gap;
+            }
             if let Some(mode) = &mode {
                 let text = Text::one(&look, role, mode, palette.accent);
                 x += widgets::paint_label(ui, x, center, text) + gap;
diff --git a/src/ui/start.rs b/src/ui/start.rs
--- a/src/ui/start.rs
+++ b/src/ui/start.rs
@@ -269,7 +269,8 @@
     };
     let mut actions = Vec::new();
     if !look.terminal {
-        status_bar(ui, skin, searching);
+        let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace);
+        status_bar(ui, skin, searching, named);
     }
     // The boards' `surface`: the content's white (the window's colour
     // here), as a table's grid and the Agents tab have it.
@@ -1373,8 +1374,14 @@
     );
 }
 
-/// The macOS status bar under the screen: that no table is open.
-fn status_bar(ui: &mut egui::Ui, skin: Skin<'_>, searching: bool) {
+/// The desktop looks' status bar under the screen: the pane the shortcuts
+/// reach (`named`), and that no table is open.
+fn status_bar(
+    ui: &mut egui::Ui,
+    skin: Skin<'_>,
+    searching: bool,
+    named: Option<super::pane_hints::Named>,
+) {
     let (look, palette) = (skin.look, skin.palette);
     egui::Panel::bottom(egui::Id::new(("start-status", skin.tab.0)))
         .exact_size(STATUS_BAR)
@@ -1393,9 +1400,15 @@
             let text = gettext(skin.locale, "No table open");
             let rect = ui.max_rect();
             let y = rect.center().y + 0.5;
+            // The pane the shortcuts reach leads the bar.
+            let mut x = rect.left();
+            if let Some(named) = named {
+                let word = named.word().say(skin.locale);
+                x += widgets::paint_pane_pill(ui, x, y, &word, look, palette) + 16.0;
+            }
             widgets::paint_label(
                 ui,
-                rect.left(),
+                x,
                 y,
                 Text::one(look, widgets::secondary(look), &text, status),
             );
diff --git a/src/ui/workspace.rs b/src/ui/workspace.rs
--- a/src/ui/workspace.rs
+++ b/src/ui/workspace.rs
@@ -418,7 +418,8 @@
         return;
     };
     if let Some(object) = workspace.object_tab(object_tab) {
-        super::ddl::footer(ui, paint, tab, object, workspace.driver);
+        let named = super::pane_hints::Named::of(ui.ctx(), tab, workspace);
+        super::ddl::footer(ui, paint, tab, (object, workspace.driver), named);
     }
 }
 
```

- [ ] **Step 4: Run the tests, then the checks**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib keyboard_pane_tests`
Expected: `test result: ok. 14 passed; 0 failed`.

Then the four checks of AGENTS.md as in Task 1, and
`assets/i18n/update.sh --check` (no message changes in this task). The
website builds with `cd docs && bin/check` where Ruby is set up; CI's
`docs.yml` runs it on the pull request.

- [ ] **Step 5: Commit**

```bash
git add src/ui/keyboard_pane_tests.rs src/ui/ddl.rs src/ui/workspace.rs src/ui/sql_editor.rs src/ui/agents.rs src/ui/start.rs docs/_guide/macos.md docs/_reference/keyboard-shortcuts.md
git commit -m "Name the pane that has the keyboard on every desktop status bar (#378)"
```

## After both tasks

- A by-eye look before the pull request: a throwaway `#[ignore]` scene in
  `src/shots.rs` (`both("scratch-pill", |harness| { workspace(harness); harness.settle(); })`),
  run with `~/.cargo/bin/cargo test --locked --features shots --lib shots::<name> -- --ignored`,
  crop the bars out of `target/shots/` with `magick`. Take the scene out
  before committing; the pictures stay local.
- No design-conformance or pixel test is added.
- The design canvas already shows the pill (the table boards' status bars
  and "Desktop – Which pane has the keyboard", with a narrow bar whose
  right end has given way). Nothing to draw.
