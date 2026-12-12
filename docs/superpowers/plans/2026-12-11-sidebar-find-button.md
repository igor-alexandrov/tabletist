# Sidebar find button Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On macOS and Windows the sidebar loses its field-shaped "Find any object…" row: quick open's way in becomes a find button (a magnifier and the key) in the schema header, beside the tree/flat switch and Reload. In the Omarchy look the key hints under the tree gain a first line, `ctrl+p find any object`.

**Architecture:** `src/ui/sidebar.rs` draws everything. `find_field` becomes `find_button`, which draws into a rect it is given, with quick open's key read once from the keymap `show` is given; `schema_header` places it left of the tree/flat switch, decides whether the keycap fits, and pushes `Action::OpenQuickOpen` or `Action::QuickOpenTyped` as the field did. `sidebar::show` takes a new `Around` struct (`show_system`, `agents`, `quick_open`) in place of two loose arguments, so the button can be lit while quick open shows. `terminal_footer` paints quick open's line first and grows to three lines.

**Tech Stack:** Rust 2024, egui, the AccessKit tree the headless tests read, GNU gettext for the catalogs.

---

## Where this sits

The spec is `docs/superpowers/specs/2026-12-11-sidebar-find-button-design.md`, option C of the designer's five. The design is on the canvas (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6, version 276), on the SQL editor page under "Sidebar search, option C": `MacSidebarSearch`, `MacSidebarSearchDark` and `OmarchySidebarSearch`. Igor approved the option on 2026-12-11. One pull request, two tasks, two commits. Base: `main` at `de4c455d`.

## Where this departs from the spec or the boards

| What the spec or the board says | What this run builds | Why |
|---|---|---|
| Rules strip: a click, Space or Enter opens quick open | A typed letter does too, with the letter in quick open's field, as the old field did | Keeps what the field did, and keeps `Action::QuickOpenTyped` in use. The canvas says so since version 276 (the spec's table) |
| Omarchy board's footer: "ctrl+b hide · o other · t tree · enter open" | The app's four hints stay ("hide · tree · open · export table") under the new line | The board copied an older footer; only the new line is this change (the spec's table) |
| Mac boards: Data and Other tabs under the header | No tabs | The app has none (the spec's table) |
| The boards draw the button at every width | The button goes where not even "…" and the schema's badge fit beside the 28 pt magnifier: a sidebar near its narrowest (below about 172 pt), or a long production schema at the default width on Windows. ⌘P/Ctrl+P still opens quick open; F6 then skips the stop | Found by the review: the menu ran under the button at 160 pt, and a production badge was dropped at the default width. Needs Igor's yes (the spec's table) |
| Spec: nothing on the room between the schema menu and the controls | The schema menu's hover keeps 2 clear of the find button, where it keeps 8 clear of the switch today | Found by rendering: with 8, Windows' Ctrl+P keycap gave way beside "public" at the default 248 pt width (5 pt short), where the board has it "just fit". The button's own 6 pt inset keeps the magnifier 8 from the menu, and the header's buttons are 2 apart |

## What this run settles

| Question | Decision | Why |
|---|---|---|
| The screen-reader name | "Find any object", a button, toggled (pressed) while quick open shows | `WidgetInfo::selected` on a button is read as toggled; "Find any object" is the keymap's own name for the command, already translated |
| Where the keyboard goes | The button claims `focus::Region::Search`, so F6 reaches it as it reached the field (and `FilterObjects`, where a key is bound to it: macOS and Windows bind none). Tab: the schema menu, the find button, Reload, the switch (Reload is made before the switch, as on `main`). The field came before the schema menu; the button comes after it, in its place on the row | Tab follows the order the controls are made in; the button is made after the menu and before Reload |
| The room rule | The keycap shows when the shown schema's whole name and its badge fit beside the button with the keycap; else the button is the 28 pt magnifier and only then is the name cut; where not even "…" and the badge fit beside the magnifier, no button. With no schema shown the same steps go by the button's own room (a review found the keycap clipped at the sidebar's left edge near its narrowest while the schemas load) | The spec, and the departure above |
| Keys typed on the start screen | `keys.rs` asks `find_button_id` where it asked `find_field_id`: a letter typed on the button is the button's | Same rule, new name |
| The tests that found the sidebar by the field | `widen_sidebar` drags from right of Reload on macOS and Windows (the button no longer reaches the sidebar's edge) | The field was full width; Reload is now the header's last control |
| The Omarchy line's colour | The key in the text colour, in the accent while the tree has the keys; "find any object" muted. A FindObject with no key has no line, and the hints start where it would; the box stays three lines | The spec; an unbound key drew " find any object" (found by the review) |
| Translations | ru "найти любой объект", pt-BR "localizar qualquer objeto"; "Find any object…" goes from the catalogs | The pt-BR one, like the rest of pt-BR, waits for a native review |

## Before you start

- One commit for each task, in the order below. Every commit passes `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo test --locked --workspace --all-targets`.
- On Igor's machine `cargo` is `~/.cargo/bin/cargo` (the mise shim fails), and a build in a worktree needs `CARGO_TARGET_DIR` set to that worktree's `target/`.
- Read `AGENTS.md`: views draw text only through `TextRole`s, focus rings come only from `src/ui/focus.rs`, keys come only from the keymap (the `tests/keys.rs` check fails on a key spelled by hand, tests included), strings go through gettext and `assets/i18n/update.sh`.
- Each step's diff applies with `git apply` from the repository's root: save the block to a file (`/tmp` is fine) and run `git apply <file>`. The catalog hunks are what `assets/i18n/update.sh` writes; their `POT-Creation-Date` line may be run again to today's date with `update.sh`, and `update.sh --check` must pass. Run `cargo fmt --all` before each commit: the code here is already formatted.
- The tests use only the Bookshop data. No test compares a picture or a position with the design.
- `crates/tabletist-db/tests/redis.rs` fails on a machine whose local Redis is Valkey (it names itself); CI runs real Redis.

## What was run before this plan was written

Both tasks' states were built here on `main` at `de4c455d`. Each passed:
- `cargo fmt --all --check`;
- `cargo clippy --locked --workspace --all-targets -- -D warnings`;
- `cargo test --locked --workspace --all-targets`: 6,259 tests after task 1 and 6,260 after task 2. The one failure in each was `crates/tabletist-db/tests/redis.rs`, because the local server is Valkey.
- `assets/i18n/update.sh --check`.

Each task's tests were run alone on the code before it, and failed as its Step 2 says. The last state also passed:
- `RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps`;
- the website's `npm run check` (25 pages).

Not run:
- the PostgreSQL, MySQL and MariaDB server tests (their test servers were down);
- CI, macOS and Windows;
- the app by hand.

The sidebar was rendered headless in the three looks, light and dark, at the shots' 1000 by 650, at rest, hovered (with its tooltip) and lit under quick open. It was compared with the canvas boards by eye, and the pictures were not kept. The render found that Windows' Ctrl+P keycap gave way beside "public" at the default width (the last departure above).

Two reviewers checked the draft:
- **Breaker.** Given the draft and the spec's summary, it wrote throwaway tests against a copy. It found three defects, each fixed in task 1 or 2 and covered there:
  - the schema menu ran under the button in a sidebar near its narrowest;
  - a long production schema lost its badge at the default width on Windows;
  - the Omarchy line did not wrap.
  It also found that a FindObject with no key drew " find any object" on Omarchy, now no line.
- **Plan reader.** It read this plan's prose against its diffs and the spec, and applied the four diffs in order to a copy of `main`. They applied cleanly and gave the checked state. It found where the prose said more than the code:
  - the Tab order;
  - the tree's 52 pt (the spec had 44);
  - a test comment that claimed a tooltip check;
  - stale comments on `margin` and `field_height`;
  - the key read twice;
  - the website's wording.
  These were fixed the same way.

Every diff here was generated again after the fixes from the checked states, and applied in order gives the last state.

The plan was then run subagent-driven on 2026-12-12, one implementer per task, with a spec review and a code review after each, and a final review of the branch. Those reviews brought these changes, now in the tasks' diffs above:
- a stray comment;
- the narrow test checking the schema's name itself;
- the production test checking that the keycap gave way;
- the button giving way while the schemas load near the narrowest width (its keycap was clipped at the sidebar's left edge);
- `schema_header`'s and `Region::Search`'s docs;
- `fn sidebar`'s doc;
- the website's "names quick open's key".

Each commit passed fmt, clippy and the whole suite as committed: 6,259 tests for task 1 and 6,260 for task 2, the Valkey one failing in each. The diffs here are those commits' own: task 1 is `a7f2f8d8`, task 2 is `22463fab`.

Not done: a test of the Omarchy line with FindObject unbound. Unbinding needs the key spelled in the test, which `tests/keys.rs` refuses outside its list.

## Files

| File | What changes |
|---|---|
| `src/ui/sidebar.rs` | `find_button` and its sizes; `Around`; the top row is the terminal look's alone; `schema_header` places the button and decides the keycap; `terminal_footer`'s first line (task 2) |
| `src/ui/workspace.rs` | Passes `Around`, with `quick_open` from `App::dialog`; `fn sidebar`'s doc (task 2) |
| `src/ui/keys.rs` | `find_button_id` |
| `src/ui/focus.rs` | `Region::Search`'s doc |
| `src/ui/sidebar_find_tests.rs` (new) | The button's place, lit state, and how it gives way; the Omarchy line (task 2) |
| `src/ui/attached_tests.rs` | A production schema keeps its badge beside the button; at the narrowest the menu clears the button |
| `src/ui/quick_open_tests.rs` | Test 11 moves to the button |
| `src/ui/mod.rs` | The module; tests that named the field name the button; `widen_sidebar` drags from right of Reload |
| `assets/i18n/{tabletist.pot,ru.po,pt-BR.po}` | "Find any object…" goes; "find any object" comes (task 2) |
| `docs/src/content/docs/browsing-data.md` | The way into quick open |

---

### Task 1: The find button in the schema header (macOS and Windows)

The field-shaped row at the top of the sidebar goes. The sidebar starts with the schema header (10 above, 6 below its 28 pt row, no rule over it), and the find button sits left of the tree/flat switch: 6, a 14 pt magnifier, 5, the keycap, 4; or the 28 pt magnifier alone where the schema's whole name would not fit beside the keycap. It is lit while quick open shows. The Omarchy look is unchanged in this task.

**Files:**
- Create: `src/ui/sidebar_find_tests.rs`
- Modify: `src/ui/sidebar.rs`, `src/ui/workspace.rs`, `src/ui/keys.rs`, `src/ui/focus.rs`, `src/ui/quick_open_tests.rs`, `src/ui/attached_tests.rs`, `src/ui/mod.rs`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`, `docs/src/content/docs/browsing-data.md`

- [ ] **Step 1: Write the failing tests**

The new file's two tests: the button sits in the schema header's row, right of the menu, and is toggled only while quick open shows; it gives way in steps as the divider is stepped narrower (`Decrement`, as a screen reader steps it): wider than 28 at the default width, then 28 with text still painted left of it on its row, and gone at the narrowest, where the menu still clears the switch. In `src/ui/attached_tests.rs` a production schema keeps its badge beside the button at the default width, and the narrowest test also checks the menu against the button. Test 11 of quick open moves to the button: click, Enter, and typed letters, and the old "Find any object…" is gone. The tests in `src/ui/mod.rs` that named the field name the button, and `widen_sidebar` drags from right of Reload.

```diff
diff --git a/src/ui/attached_tests.rs b/src/ui/attached_tests.rs
index ebbfe1f6..654823c4 100644
--- a/src/ui/attached_tests.rs
+++ b/src/ui/attached_tests.rs
@@ -297,12 +297,72 @@ fn at_the_narrowest_the_schema_picker_keeps_clear_of_the_header_s_buttons() {
             picker.right() < buttons,
             "{name}: {picker:?} under {buttons}"
         );
+        // Nor under the find button, where it still shows.
+        let find = crate::testing::bounds(&tree, "Find any object", egui::accesskit::Role::Button);
+        if let Some(find) = find {
+            assert!(
+                picker.right() <= find.left(),
+                "{name}: {picker:?} under {find:?}"
+            );
+        }
         let node = crate::testing::node(&tree, "Schema", role).unwrap();
         let (_, picker) = tree.nodes.iter().find(|(id, _)| *id == node).unwrap();
         assert_eq!(picker.description(), Some("dev"), "{name}");
     }
 }
 
+/// A production schema keeps its badge at the sidebar's default width:
+/// the find button gives way first, its keycap and then itself, and the
+/// menu keeps clear of what is left of it.
+#[test]
+fn a_production_schema_keeps_its_badge_beside_the_find_button() {
+    for look in [Look::macos(), Look::standard()] {
+        let name = look.name;
+        let mut harness = Harness::with_size(egui::vec2(1200.0, 800.0));
+        harness.set_look(look);
+        let id = bookshop(&mut harness);
+        let tab = opened(&mut harness, &id);
+        harness.app.apply(Action::ShowSchema {
+            tab,
+            schema: "bookshop_production".into(),
+        });
+        if let Command::ListObjects {
+            session,
+            request,
+            schema,
+        } = last_sent(&harness.app)
+        {
+            let (session, request, schema) = (*session, *request, schema.clone());
+            harness.app.apply(Action::Backend(Event::Objects {
+                session,
+                request,
+                schema,
+                result: Ok(Vec::new()),
+            }));
+        }
+        let tree = harness.settle();
+        let badge = Environment::Production.label(Platform::of(&look));
+        assert!(
+            harness.painted.iter().any(|(text, _)| *text == badge),
+            "{name}: no {badge} badge in {:?}",
+            harness.painted
+        );
+        let role = egui::accesskit::Role::ComboBox;
+        let picker = crate::testing::bounds(&tree, "Schema", role).unwrap();
+        let find = crate::testing::bounds(&tree, "Find any object", egui::accesskit::Role::Button);
+        if let Some(find) = find {
+            assert!(
+                picker.right() <= find.left(),
+                "{name}: {picker:?} under {find:?}"
+            );
+            assert!(
+                find.width() < 28.5,
+                "{name}: the keycap stayed beside a production badge: {find:?}"
+            );
+        }
+    }
+}
+
 /// One rule parts the own schemas from the attached ones: above the first
 /// attached schema, one of no environment included, which has no badge,
 /// and none between two attached schemas.
diff --git a/src/ui/mod.rs b/src/ui/mod.rs
index 4aac6f66..6baf786a 100644
--- a/src/ui/mod.rs
+++ b/src/ui/mod.rs
@@ -172,6 +172,8 @@ pub mod settings;
 mod settings_access_tests;
 pub mod sidebar;
 #[cfg(test)]
+mod sidebar_find_tests;
+#[cfg(test)]
 mod source_names_tests;
 pub mod sql_complete;
 pub mod sql_editor;
@@ -722,7 +724,7 @@ mod tests {
                         let filter = node.role() == egui::accesskit::Role::TextInput
                             && node.placeholder() == Some("filter objects");
                         let find = node.role() == egui::accesskit::Role::Button
-                            && node.label() == Some("Find any object…");
+                            && node.label() == Some("Find any object");
                         filter || find
                     }),
                     "the sidebar filter is missing in {} at {size:?}",
@@ -8266,21 +8268,24 @@ value_tags   = true
 
     /// Drags the sidebar's edge as far right as it goes.
     fn widen_sidebar(harness: &mut Harness) {
-        let filter = |harness: &mut Harness| {
+        let edge = |harness: &mut Harness| {
             let tree = harness.settle();
             let filter = crate::testing::bounds(&tree, "Filter", egui::accesskit::Role::TextInput);
-            let find = || {
+            // macOS and Windows: Reload, the header's last control.
+            let reload = || {
                 let role = egui::accesskit::Role::Button;
-                crate::testing::bounds(&tree, "Find any object…", role)
+                crate::testing::bounds(&tree, "Reload objects", role)
             };
-            filter.or_else(find).expect("the sidebar's field")
+            filter
+                .or_else(reload)
+                .expect("the sidebar's rightmost control")
         };
-        let before = filter(harness);
-        // The edge is a few points right of the filter field.
+        let before = edge(harness);
+        // The edge is a few points right of the filter field, or of Reload.
         for step in 0..40 {
             let at = egui::pos2(before.right() + step as f32, before.bottom() + 150.0);
             drag(harness, at, at + egui::vec2(600.0, 0.0));
-            if filter(harness).right() > before.right() + 100.0 {
+            if edge(harness).right() > before.right() + 100.0 {
                 return;
             }
         }
@@ -13753,7 +13758,7 @@ value_tags   = true
         }
         // The tree and the grid are one stop each: the arrows move in them.
         for expected in [
-            "Find any object…",
+            "Find any object",
             "Objects",
             "Rows",
             "Count",
@@ -13915,12 +13920,12 @@ value_tags   = true
             let forward: Vec<String> = (0..6)
                 .map(|_| step(&mut harness, Modifiers::NONE))
                 .collect();
-            // The sidebar's field: the terminal look's filter, the
-            // others' way into quick open.
+            // The sidebar's stop: the terminal look's filter, the
+            // others' find button.
             let field = if look.terminal {
                 "Filter"
             } else {
-                "Find any object…"
+                "Find any object"
             };
             assert_eq!(
                 forward,
diff --git a/src/ui/quick_open_tests.rs b/src/ui/quick_open_tests.rs
index e1628ba2..0730ca53 100644
--- a/src/ui/quick_open_tests.rs
+++ b/src/ui/quick_open_tests.rs
@@ -660,13 +660,15 @@ fn omarchy_ctrl_n_and_ctrl_p_move_the_pick() {
     assert!(matches!(harness.app.dialog, Some(Dialog::QuickOpen(_))));
 }
 
-/// Test 11: the macOS sidebar's search field opens quick open.
+/// Test 11: the macOS and Windows sidebar's find button opens quick open.
 #[test]
-fn the_sidebar_field_opens_quick_open() {
+fn the_sidebar_find_button_opens_quick_open() {
     for look in [Look::macos(), Look::standard()] {
         let (mut harness, _tab) = bookshop(look);
         harness.settle();
-        harness.click("Find any object…");
+        // The field-shaped row is gone.
+        assert!(!harness.has("Find any object…"), "{}", look.name);
+        harness.click("Find any object");
         assert!(
             matches!(harness.app.dialog, Some(Dialog::QuickOpen(_))),
             "{}",
@@ -675,11 +677,11 @@ fn the_sidebar_field_opens_quick_open() {
         harness.press(Key::Escape, Modifiers::NONE);
         // With the keyboard on it, Enter opens quick open, and what is
         // typed goes into quick open's field.
-        reach(&mut harness, "Find any object…");
+        reach(&mut harness, "Find any object");
         harness.press(Key::Enter, Modifiers::NONE);
         assert!(matches!(harness.app.dialog, Some(Dialog::QuickOpen(_))));
         harness.press(Key::Escape, Modifiers::NONE);
-        reach(&mut harness, "Find any object…");
+        reach(&mut harness, "Find any object");
         type_text(&mut harness, "pu");
         type_text(&mut harness, "b");
         assert_eq!(quick_open(&harness).query, "pub", "{}", look.name);
@@ -687,7 +689,7 @@ fn the_sidebar_field_opens_quick_open() {
     // The terminal look's `/` line filters the tree, as it did.
     let (mut harness, tab) = bookshop(Look::omarchy());
     harness.settle();
-    assert!(!harness.has("Find any object…"));
+    assert!(!harness.has("Find any object"));
     reach(&mut harness, "Objects");
     super::tests::type_key(&mut harness, Key::Slash, "/");
     type_text(&mut harness, "pub");
diff --git a/src/ui/sidebar_find_tests.rs b/src/ui/sidebar_find_tests.rs
new file mode 100644
index 00000000..2f3bf36f
--- /dev/null
+++ b/src/ui/sidebar_find_tests.rs
@@ -0,0 +1,145 @@
+//! The sidebar's way into quick open: the find button in the schema
+//! header on macOS and Windows.
+
+use egui::accesskit::Role;
+use egui::{Key, Modifiers};
+
+use crate::model::{ConnTabId, Dialog};
+use crate::testing::{Harness, bookshop_objects, fixture_connection};
+use crate::theme::Look;
+
+/// The Bookshop, connected in `look`.
+fn bookshop(look: Look) -> (Harness, ConnTabId) {
+    let mut harness = Harness::new();
+    harness.set_look(look);
+    let tab = harness.connect_with(fixture_connection(), bookshop_objects());
+    harness.settle();
+    (harness, tab)
+}
+
+/// Where the find button sits.
+fn find(harness: &mut Harness) -> egui::Rect {
+    let tree = harness.settle();
+    crate::testing::bounds(&tree, "Find any object", Role::Button).expect("the find button")
+}
+
+/// Whether the find button is said to be pressed (a selected button is
+/// toggled to a screen reader).
+fn find_pressed(harness: &mut Harness) -> bool {
+    let tree = harness.settle();
+    let id = crate::testing::node(&tree, "Find any object", Role::Button).expect("the find button");
+    tree.nodes
+        .iter()
+        .find(|(node, _)| *node == id)
+        .is_some_and(|(_, node)| node.toggled() == Some(egui::accesskit::Toggled::True))
+}
+
+/// The find button sits in the schema header's row, where the field's row
+/// was taken out, and is lit (said as pressed) while quick open shows.
+#[test]
+fn the_find_button_sits_in_the_schema_header_and_lights_with_quick_open() {
+    for look in [Look::macos(), Look::standard()] {
+        let (mut harness, _tab) = bookshop(look);
+        let tree = harness.settle();
+        let schema =
+            crate::testing::bounds(&tree, "Schema", Role::ComboBox).expect("the schema picker");
+        let button = find(&mut harness);
+        assert!(
+            (button.center().y - schema.center().y).abs() <= 1.0,
+            "the find button at {button:?} is off the schema row {schema:?} in {}",
+            look.name
+        );
+        assert!(button.left() > schema.right(), "{}", look.name);
+        assert!(!find_pressed(&mut harness), "{}", look.name);
+        harness.press(Key::P, Modifiers::COMMAND);
+        assert!(
+            matches!(harness.app.dialog, Some(Dialog::QuickOpen(_))),
+            "{}",
+            look.name
+        );
+        assert!(find_pressed(&mut harness), "{}", look.name);
+        harness.press(Key::Escape, Modifiers::NONE);
+        assert!(!find_pressed(&mut harness), "{}", look.name);
+    }
+}
+
+/// Asks the sidebar's divider, as a screen reader would, to step narrower
+/// (`Decrement`) or to go to a fraction of the window (`SetValue`).
+fn divider(harness: &mut Harness, action: egui::accesskit::Action, value: Option<f64>) {
+    let tree = harness.settle();
+    // The sidebar's divider: the leftmost.
+    let (divider, _) = tree
+        .nodes
+        .iter()
+        .filter(|(_, node)| node.role() == Role::Splitter)
+        .filter_map(|(id, node)| Some((*id, node.bounds()?.x0)))
+        .min_by(|(_, a), (_, b)| a.total_cmp(b))
+        .expect("the sidebar's divider");
+    harness.frame(vec![egui::Event::AccessKitActionRequest(
+        egui::accesskit::ActionRequest {
+            target_tree: egui::accesskit::TreeId::ROOT,
+            target_node: divider,
+            action,
+            data: value.map(egui::accesskit::ActionData::NumericValue),
+        },
+    )]);
+    harness.settle();
+}
+
+/// The find button gives way before the schema's name: at the default
+/// width it shows its keycap; narrower, the keycap goes first and the
+/// button is the magnifier alone, with the name still drawn left of it;
+/// at the narrowest the button goes too, and the menu keeps its name.
+#[test]
+fn the_find_button_gives_way_in_a_narrow_sidebar() {
+    for look in [Look::macos(), Look::standard()] {
+        let (mut harness, _tab) = bookshop(look);
+        let wide = find(&mut harness);
+        assert!(
+            wide.width() > 28.5,
+            "no keycap at the default width in {}: {wide:?}",
+            look.name
+        );
+        let mut narrow = None;
+        for _ in 0..12 {
+            divider(&mut harness, egui::accesskit::Action::Decrement, None);
+            let tree = harness.settle();
+            match crate::testing::bounds(&tree, "Find any object", Role::Button) {
+                Some(button) if button.width() < 28.5 => {
+                    narrow = Some(button);
+                    break;
+                }
+                Some(_) => {}
+                None => panic!("the button went before its keycap in {}", look.name),
+            }
+        }
+        let narrow = narrow.unwrap_or_else(|| panic!("the keycap stayed in {}", look.name));
+        assert!(
+            (narrow.width() - 28.0).abs() < 0.5,
+            "{}: {narrow:?}",
+            look.name
+        );
+        // The schema's name (or what of it fits) is still drawn left of
+        // it, on its row.
+        let named = harness.text_rects.iter().any(|(text, rect)| {
+            let kept = text.trim_end_matches('…').to_lowercase();
+            (kept.is_empty() && text.ends_with('…')
+                || !kept.is_empty() && "main".starts_with(&kept))
+                && (rect.center().y - narrow.center().y).abs() <= 2.0
+                && rect.right() <= narrow.left()
+        });
+        assert!(named, "no schema name beside the button in {}", look.name);
+        // At the narrowest the button goes; the menu stays, clear of the
+        // switch.
+        divider(&mut harness, egui::accesskit::Action::SetValue, Some(0.0));
+        assert!(!harness.has("Find any object"), "{}", look.name);
+        let tree = harness.settle();
+        let picker = crate::testing::bounds(&tree, "Schema", Role::ComboBox).expect("the menu");
+        let switch = crate::testing::bounds(&tree, "Tree", Role::RadioButton).expect("the switch");
+        assert!(
+            picker.right() < switch.left(),
+            "{}: {picker:?} {switch:?}",
+            look.name
+        );
+    }
+}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test --locked --lib -- sidebar_find_tests attached_tests the_sidebar_find_button_opens_quick_open tab_reaches_the_main_controls f6_steps_through_the_parts_of_the_window every_look_lays_out_at_small_and_large_sizes`

Expected: FAIL, six tests:
- `the_find_button_sits_in_the_schema_header_and_lights_with_quick_open` and `the_find_button_gives_way_in_a_narrow_sidebar` panic with "the find button" (there is no button named "Find any object" yet).
- `the_sidebar_find_button_opens_quick_open` fails its first assertion with "macos": "Find any object…" is still there.
- `every_look_lays_out_at_small_and_large_sizes`: "the sidebar filter is missing in standard at [720.0 480.0]".
- `f6_steps_through_the_parts_of_the_window`: the fifth stop is "Find any object…" where "Find any object" is expected.
- `tab_reaches_the_main_controls`: "Find any object not reached".

The rest pass before and after:
- `a_production_schema_keeps_its_badge_beside_the_find_button` and the narrowest test in `src/ui/attached_tests.rs` guard against the button. With no button on `main` they have nothing to check beyond the badge, which `main` already draws.
- `a_toolbar_too_narrow_for_its_menus_keeps_run_and_run_all` and `the_menus_stay_in_reach_in_the_smallest_window_beside_the_widest_sidebar` use `widen_sidebar`, which now drags from right of Reload; `main` has Reload too.

- [ ] **Step 3: Build the button**

In `src/ui/sidebar.rs`: `find_field` becomes `find_button` (`find_button_id`, `KEYCAP_PAD`, `KEYCAP_HEIGHT`, `keycap_width`, `find_width`, `Find`), drawn into the rect `schema_header` gives it; `show` takes `Around` and reads `find_key` from its keymap; the top row is drawn only in the terminal look, so `field_height` becomes the terminal's `FILTER_HEIGHT`; `SchemaHeader` gains `find`, and `schema_header` decides whether the button shows and with its keycap, keeps the name and badge clear of it, and makes it before Reload and the switch. `src/ui/workspace.rs` passes `Around`. `src/ui/keys.rs` asks `find_button_id`, and `Region::Search`'s doc in `src/ui/focus.rs` names the button. The catalogs drop "Find any object…" and list `src/ui/sidebar.rs` under "Find any object". The website names the magnifier, with the key beside it where there is room.

```diff
diff --git a/assets/i18n/pt-BR.po b/assets/i18n/pt-BR.po
index 5055bc6f..f92cd55f 100644
--- a/assets/i18n/pt-BR.po
+++ b/assets/i18n/pt-BR.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-10 22:15-0500\n"
+"POT-Creation-Date: 2026-12-11 22:19-0500\n"
 "PO-Revision-Date: 2026-11-19 16:11-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -1284,7 +1284,7 @@ msgstr "Filtrar os objetos da barra lateral"
 msgid "Filter with a WHERE line"
 msgstr "Filtrar com uma expressão WHERE"
 
-#: crates/tabletist-core/src/keymap.rs
+#: crates/tabletist-core/src/keymap.rs src/ui/sidebar.rs
 msgid "Find any object"
 msgstr "Localizar qualquer objeto"
 
@@ -11021,10 +11021,6 @@ msgstr "atualizar agora"
 msgid "Copy name"
 msgstr "Copiar nome"
 
-#: src/ui/sidebar.rs
-msgid "Find any object…"
-msgstr "Localizar qualquer objeto…"
-
 #: src/ui/sidebar.rs
 msgid "Import comes after Export"
 msgstr "A importação vem depois da exportação"
diff --git a/assets/i18n/ru.po b/assets/i18n/ru.po
index 71f19a19..cf2b4446 100644
--- a/assets/i18n/ru.po
+++ b/assets/i18n/ru.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-10 22:15-0500\n"
+"POT-Creation-Date: 2026-12-11 22:19-0500\n"
 "PO-Revision-Date: 2026-11-17 22:38-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -1284,7 +1284,7 @@ msgstr "Фильтровать объекты боковой панели"
 msgid "Filter with a WHERE line"
 msgstr "Фильтровать строкой WHERE"
 
-#: crates/tabletist-core/src/keymap.rs
+#: crates/tabletist-core/src/keymap.rs src/ui/sidebar.rs
 msgid "Find any object"
 msgstr "Найти любой объект"
 
@@ -11152,10 +11152,6 @@ msgstr "обновить сейчас"
 msgid "Copy name"
 msgstr "Копировать имя"
 
-#: src/ui/sidebar.rs
-msgid "Find any object…"
-msgstr "Найти любой объект…"
-
 #: src/ui/sidebar.rs
 msgid "Import comes after Export"
 msgstr "Импорт появится после экспорта"
diff --git a/assets/i18n/tabletist.pot b/assets/i18n/tabletist.pot
index 1245b83d..cd7ecf7b 100644
--- a/assets/i18n/tabletist.pot
+++ b/assets/i18n/tabletist.pot
@@ -8,7 +8,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-10 22:15-0500\n"
+"POT-Creation-Date: 2026-12-11 22:19-0500\n"
 "PO-Revision-Date: YEAR-MO-DA HO:MI+ZONE\n"
 "Last-Translator: FULL NAME <EMAIL@ADDRESS>\n"
 "Language-Team: LANGUAGE <LL@li.org>\n"
@@ -901,7 +901,7 @@ msgstr ""
 msgid "Close the groups"
 msgstr ""
 
-#: crates/tabletist-core/src/keymap.rs
+#: crates/tabletist-core/src/keymap.rs src/ui/sidebar.rs
 msgid "Find any object"
 msgstr ""
 
@@ -10720,10 +10720,6 @@ msgstr ""
 msgid "download again"
 msgstr ""
 
-#: src/ui/sidebar.rs
-msgid "Find any object…"
-msgstr ""
-
 #: src/ui/sidebar.rs
 msgid "mview"
 msgstr ""
diff --git a/docs/src/content/docs/browsing-data.md b/docs/src/content/docs/browsing-data.md
index faa10316..eb8d7a82 100644
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -20,7 +20,7 @@ also list them flat, with full names.
 
 Quick open (:key[Mod+P]{omarchy="Ctrl+P"}) finds any
 table or view by name without the sidebar, in this connection or in every
-open one. :look[On macOS and Windows the sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list.]{all}:look[The sidebar's "Find any object…" field opens it, and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win linux}:look[In the sidebar, `/` filters its list.]{omarchy}
+open one. :look[On macOS and Windows the magnifier beside the sidebar's schema opens it (with the key beside it where there is room), and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list.]{all}:look[The magnifier beside the sidebar's schema opens it (with the key beside it where there is room), and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win linux}:look[In the sidebar, `/` filters its list.]{omarchy}
 
 System schemas such as `pg_catalog` and `information_schema` are hidden.
 [A setting](/tabletist/settings-file/)
diff --git a/src/ui/focus.rs b/src/ui/focus.rs
index 9dcc73d1..5adb03df 100644
--- a/src/ui/focus.rs
+++ b/src/ui/focus.rs
@@ -82,7 +82,7 @@ fn regions_id() -> Id {
 pub enum Region {
     /// The connection bar: Connections, then a chip for each connection.
     Header,
-    /// The sidebar's filter.
+    /// The sidebar's filter (Omarchy) or find button (macOS and Windows).
     Search,
     /// The object tree.
     Tree,
diff --git a/src/ui/keys.rs b/src/ui/keys.rs
index e9447dc6..cc79188b 100644
--- a/src/ui/keys.rs
+++ b/src/ui/keys.rs
@@ -703,7 +703,7 @@ pub fn handle(app: &mut App, ctx: &egui::Context) {
     // keyboard is: a character typed with no text field holding the
     // keyboard asks for the search field, and is left in the frame for it
     // to read. So the keyboard can stay in the sidebar until a letter is
-    // typed. The sidebar's search field keeps what is typed on it: it is
+    // typed. The sidebar's find button keeps what is typed on it: it is
     // quick open's way in, and takes it there.
     // Keys held with Cmd, Ctrl or Alt are shortcuts, and bring no
     // character. A space alone is no search: Space presses the focused
@@ -713,7 +713,7 @@ pub fn handle(app: &mut App, ctx: &egui::Context) {
     if on_start_screen
         && !app.look.terminal
         && !ctx.text_edit_focused()
-        && !ctx.memory(|memory| memory.has_focus(crate::ui::sidebar::find_field_id(active)))
+        && !ctx.memory(|memory| memory.has_focus(crate::ui::sidebar::find_button_id(active)))
         && typed_chars(ctx).into_iter().any(|char| {
             !char.is_whitespace()
                 && window_letter(&app.keymap, app.layout(), scopes, char).is_none()
diff --git a/src/ui/sidebar.rs b/src/ui/sidebar.rs
index b6e589f3..ca037082 100644
--- a/src/ui/sidebar.rs
+++ b/src/ui/sidebar.rs
@@ -1,6 +1,6 @@
-//! The sidebar: filter, the schema picker, the shown
-//! schema's objects in prefix groups or one flat list, and the button that
-//! opens a SQL editor.
+//! The sidebar: the terminal look's filter, the schema picker with quick
+//! open's find button (macOS and Windows), the shown schema's objects in
+//! prefix groups or one flat list, and the button that opens a SQL editor.
 
 use egui::{CornerRadius, Id, Rect, Role, Sense, WidgetInfo, pos2, vec2};
 use tabletist_db::{ObjectKind, ObjectRef};
@@ -23,79 +23,119 @@ fn default_width(look: &Look) -> f32 {
     if look.terminal { 265.0 } else { 249.0 }
 }
 
-/// Space around the filter field: macOS 12 (8 under), terminal 10 (6).
+/// Space at the sidebar's sides: macOS 12, terminal 10 (also above its
+/// filter field).
 fn margin(look: &Look) -> f32 {
     if look.terminal { 10.0 } else { 12.0 }
 }
 
-/// The filter field's height: the design's 30 and 34 and the 1 pt border it
-/// draws outside them (its boxes are content-box).
-fn field_height(look: &Look) -> f32 {
-    if look.terminal { 32.0 } else { 36.0 }
-}
+/// The terminal look's filter field's height: the design's 30 and the 1 pt
+/// border it draws outside it (its boxes are content-box).
+const FILTER_HEIGHT: f32 = 32.0;
 
-/// Where the macOS and Windows sidebar's search field keeps the keyboard,
+/// Where the macOS and Windows sidebar's find button keeps the keyboard,
 /// by window.
-pub(crate) fn find_field_id(tab: ConnTabId) -> Id {
+pub(crate) fn find_button_id(tab: ConnTabId) -> Id {
     Id::unique(("sidebar-find", tab.0))
 }
 
-/// The macOS and Windows sidebar's search field, which is quick open's
-/// way in: a box like the filter's, with the magnifier, "Find any
-/// object…" and quick open's key at its right. A click, or Space or Enter
-/// while it has the keyboard, opens quick open (the response is clicked);
-/// what is typed while it has the keyboard is returned, for quick open's
-/// field. A button to a screen reader, named as it reads.
-fn find_field(
-    ui: &mut egui::Ui,
+/// The find button's keycap: the key 3 in from its 1 pt border, 16 tall.
+const KEYCAP_PAD: f32 = 3.0;
+const KEYCAP_HEIGHT: f32 = 16.0;
+
+/// The keycap's width: the key in the shortcut text, its padding and its
+/// border.
+fn keycap_width(ui: &egui::Ui, look: &Look, key: &Written) -> f32 {
+    TextRole::Shortcut.width(ui.ctx(), look.faces, key.as_str()) + 2.0 * (KEYCAP_PAD + 1.0)
+}
+
+/// The find button's width: 6, the 14 pt magnifier, 5, the keycap and 4;
+/// or the 28 pt magnifier alone, without the keycap or with no key to
+/// write.
+fn find_width(ui: &egui::Ui, look: &Look, key: &Written, keycap: bool) -> f32 {
+    if keycap && !key.as_str().is_empty() {
+        6.0 + 14.0 + 5.0 + keycap_width(ui, look, key) + 4.0
+    } else {
+        28.0
+    }
+}
+
+/// What the find button draws: quick open's key, whether the keycap
+/// fits, and whether quick open shows (the button is lit).
+#[derive(Clone, Copy)]
+struct Find<'a> {
+    key: &'a Written,
+    keycap: bool,
+    lit: bool,
+}
+
+/// Quick open's way in on macOS and Windows: a magnifier and quick open's
+/// key in the schema header, at `rect`. A click, or Space or Enter while
+/// it has the keyboard, opens quick open (the response is clicked); what
+/// is typed while it has the keyboard is returned, for quick open's field.
+/// Lit while quick open shows, and said as pressed then.
+fn find_button(
+    ui: &egui::Ui,
     tab: ConnTabId,
-    size: egui::Vec2,
-    key: &Written,
-    (look, palette, locale): (&Look, &Palette, Locale),
+    rect: Rect,
+    find: Find<'_>,
+    (locale, look, palette): (Locale, &Look, &Palette),
 ) -> (egui::Response, Option<String>) {
-    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
-    let response = ui.interact(rect, find_field_id(tab), Sense::click());
-    let name = gettext(locale, "Find any object…");
-    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
+    let response = ui.interact(rect, find_button_id(tab), Sense::click());
+    let name = gettext(locale, "Find any object");
+    response.widget_info(|| WidgetInfo::selected(Role::Button, true, find.lit, &name));
     focus::region(ui, focus::Region::Search, rect.expand(8.0));
     focus::claim(ui, focus::Region::Search, &response);
-    let corner = CornerRadius::same(look.radius);
-    focus::hint(
-        ui,
-        &response,
-        rect,
-        focus::Ring::Field { radius: corner.nw },
-    );
-    let painter = ui.painter();
-    painter.rect_filled(rect, corner, palette.window);
-    let border = if response.hovered() {
-        palette.outline
+    let fill = if find.lit {
+        Some(palette.selection)
+    } else if response.is_pointer_button_down_on() {
+        Some(palette.surface_active)
+    } else if response.hovered() {
+        Some(palette.surface_hover)
     } else {
-        palette.border
+        None
+    };
+    if let Some(fill) = fill {
+        ui.painter()
+            .rect_filled(rect, CornerRadius::same(look.radius), fill);
+    }
+    let tint = if find.lit {
+        palette.accent
+    } else if response.hovered() {
+        palette.text
+    } else {
+        palette.secondary
     };
-    painter.rect_stroke(
-        rect,
-        corner,
-        egui::Stroke::new(widgets::hairline(ui), border),
-        egui::StrokeKind::Inside,
-    );
     let y = rect.center().y;
-    let icon = Rect::from_center_size(pos2(rect.left() + 11.0 + 7.0, y), vec2(14.0, 14.0));
-    Icon::Search.image(palette.dim, 14.0).paint_at(ui, icon);
-    let role = TextRole::UiBody;
-    let right = rect.right() - 10.0;
-    let shortcut = || Text::one(look, TextRole::Shortcut, key.as_str(), palette.dim);
-    let key_width = if key.as_str().is_empty() {
-        0.0
+    let keycap = find.keycap && !find.key.as_str().is_empty();
+    let icon_x = if keycap {
+        rect.left() + 6.0 + 7.0
     } else {
-        widgets::paint_text_right(ui, right, y, shortcut()) + 8.0
+        rect.center().x
     };
-    let left = rect.left() + 11.0 + 14.0 + 8.0;
-    let room = (right - key_width - left).max(0.0);
-    let shown = crate::ui::grid::ellipsize(&name, room, false, |text| {
-        role.width(ui.ctx(), look.faces, text)
-    });
-    widgets::paint_text(ui, left, y, Text::one(look, role, &shown, palette.dim));
+    Icon::Search.image(tint, 14.0).paint_at(
+        ui,
+        Rect::from_center_size(pos2(icon_x, y), vec2(14.0, 14.0)),
+    );
+    if keycap {
+        let cap = Rect::from_min_size(
+            pos2(rect.left() + 6.0 + 14.0 + 5.0, y - KEYCAP_HEIGHT / 2.0),
+            vec2(keycap_width(ui, look, find.key), KEYCAP_HEIGHT),
+        );
+        let (line, ink) = if find.lit {
+            (palette.accent, palette.accent)
+        } else {
+            (palette.border, palette.dim)
+        };
+        ui.painter().rect_stroke(
+            cap,
+            CornerRadius::same(4),
+            egui::Stroke::new(widgets::hairline(ui), line),
+            egui::StrokeKind::Inside,
+        );
+        let text = Text::one(look, TextRole::Shortcut, find.key.as_str(), ink);
+        widgets::paint_text(ui, cap.left() + 1.0 + KEYCAP_PAD, y, text);
+    }
     // Space and Enter press it while it has the keyboard, as a button.
     let pressed = response.has_focus()
         && ui.input_mut(|input| {
@@ -120,7 +160,7 @@ fn find_field(
             })
         })
         .filter(|typed| !typed.is_empty());
-    let mut response = response;
+    let mut response = widgets::Tip::keyed(&name, find.key).on(response, look);
     if pressed {
         response.flags |= egui::response::Flags::CLICKED;
     }
@@ -164,25 +204,37 @@ fn kind_tag(locale: Locale, kind: ObjectKind) -> Option<String> {
     }
 }
 
+/// What the sidebar shows besides its workspace.
+pub struct Around {
+    /// The setting that lists the system's schemas.
+    pub show_system: bool,
+    /// What the Agents entry says, where it has one.
+    pub agents: Option<AgentsHere>,
+    /// Quick open shows: the find button is lit.
+    pub quick_open: bool,
+}
+
 /// Draws the sidebar of the workspace `tab`, and returns what it asks for.
-/// `show_system` is the setting that lists the system's schemas; `agents`
-/// what the Agents entry says, where it has one. The terminal look's filter
-/// line edits the tree's filter in place, and the sidebar takes the tree's
-/// request to scroll its cursor into view.
+/// The terminal look's filter line edits the tree's filter in place, and
+/// the sidebar takes the tree's request to scroll its cursor into view.
 pub fn show(
     ui: &mut egui::Ui,
     paint: Paint,
     tab: ConnTabId,
     workspace: &mut Workspace,
     keymap: &Keymap,
-    show_system: bool,
-    agents: Option<AgentsHere>,
+    around: Around,
 ) -> Vec<Action> {
     let Paint {
         locale,
         palette,
         look,
     } = paint;
+    let Around {
+        show_system,
+        agents,
+        quick_open,
+    } = around;
     // The keys under the tree, as the keymap writes them for the look.
     let layout = paint.layout();
     let hints = HINTS.map(|(command, label)| {
@@ -191,6 +243,8 @@ pub fn show(
             label.say(paint.locale).into_owned(),
         )
     });
+    // Quick open's key, on the find button (macOS and Windows).
+    let find_key = keymap.key(layout, Command::FindObject);
     let sql_key = keymap.key(layout, Command::NewSqlTab);
     let history_key = keymap.key(layout, Command::History);
     // The Agents entry, where agents can reach the app: what it says, and
@@ -296,21 +350,14 @@ pub fn show(
             widgets::vline(ui, full.right() + 0.5, full.y_range(), palette.outline);
             let pad = margin(&look);
             ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
-            ui.add_space(pad);
-            ui.horizontal(|ui| {
+            // The terminal look's `/` line filters the tree. macOS and
+            // Windows have none: quick open's way in is in the schema
+            // header.
+            if look.terminal {
                 ui.add_space(pad);
-                let size = vec2(full.width() - 2.0 * pad, field_height(&look));
-                // The macOS and Windows field is quick open's: it opens
-                // it. The terminal look's `/` line filters the tree.
-                if !look.terminal {
-                    let key = crate::ui::keys::written(ui.ctx(), &look, Command::FindObject);
-                    let (field, typed) = find_field(ui, tab, size, &key, (&look, &palette, locale));
-                    if let Some(typed) = typed {
-                        actions.push(Action::QuickOpenTyped(typed));
-                    } else if field.clicked() {
-                        actions.push(Action::OpenQuickOpen);
-                    }
-                } else {
+                ui.horizontal(|ui| {
+                    ui.add_space(pad);
+                    let size = vec2(full.width() - 2.0 * pad, FILTER_HEIGHT);
                     let hint = gettext(locale, "filter objects");
                     let style = widgets::FieldStyle {
                         fill: Some(palette.window),
@@ -337,9 +384,9 @@ pub fn show(
                     if field.has_focus() && workspace.pane != crate::model::Pane::Tree {
                         actions.push(Action::GiveTreeKeys(tab));
                     }
-                }
-            });
-            ui.add_space(if look.terminal { 6.0 } else { 8.0 });
+                });
+                ui.add_space(6.0);
+            }
             schema_header(
                 ui,
                 tab,
@@ -352,6 +399,7 @@ pub fn show(
                     locale,
                     look: &look,
                     palette: &palette,
+                    find: (!look.terminal).then_some((&find_key, quick_open)),
                 },
                 &mut actions,
             );
@@ -851,12 +899,14 @@ fn sql_button(
     }
 }
 
-/// What the schema header draws with.
+/// What the schema header draws with: on macOS and Windows, also quick
+/// open's key and whether quick open shows, for its find button.
 #[derive(Clone, Copy)]
 struct SchemaHeader<'a> {
     locale: Locale,
     look: &'a Look,
     palette: &'a Palette,
+    find: Option<(&'a Written, bool)>,
 }
 
 /// The schemas a Files tab's session attached, each with its environment
@@ -904,7 +954,10 @@ pub(crate) fn schema_choices(
         .collect()
 }
 
-/// The schema picker, the tree/flat switch and Refresh.
+/// The schema picker, and from the right Reload, the tree/flat switch and
+/// (macOS and Windows) the find button. The find button gives way before
+/// the schema's name and badge: its key first, then the button itself,
+/// before the name is cut.
 #[allow(clippy::too_many_arguments)] // one call site; the pieces are unrelated
 fn schema_header(
     ui: &mut egui::Ui,
@@ -921,19 +974,18 @@ fn schema_header(
         locale,
         look,
         palette,
+        find,
     } = skin;
     let width = ui.available_width();
-    // macOS: a rule, then 8 above and 4 below a 28 pt row, 16 in and 8 from
-    // the right. Terminal: 4 above and below a 22 pt row, 12 in and 8.
+    // macOS: the sidebar's first line, 10 above and 6 below a 28 pt row, 16
+    // in and 8 from the right. Terminal: 4 above and below a 22 pt row, 12
+    // in and 8.
     let (above, row, below, left_pad) = if look.terminal {
         (4.0, 22.0, 4.0, 12.0)
     } else {
-        (8.0, 28.0, 4.0, 16.0)
+        (10.0, 28.0, 6.0, 16.0)
     };
     let (band, _) = ui.allocate_exact_size(vec2(width, above + row + below), Sense::hover());
-    if !look.terminal {
-        widgets::hline(ui, band.x_range(), band.top() + 0.5, palette.surface_hover);
-    }
     let rect = Rect::from_min_size(pos2(band.left(), band.top() + above), vec2(width, row));
     let left = rect.left() + left_pad;
     let center = rect.center().y;
@@ -948,34 +1000,58 @@ fn schema_header(
         true => crate::ui::workspace::Badge::Plain,
         false => crate::ui::workspace::Badge::Mac,
     };
+    let (glyph_width, gap) = if look.terminal {
+        (8.0, 4.0)
+    } else {
+        (10.0, 4.0)
+    };
+    let measure = |text: &str| {
+        widgets::section_label(text, look, palette)
+            .layout(ui.ctx())
+            .width()
+    };
+    let wide = |environment| {
+        6.0 + crate::ui::workspace::env_badge_width(ui, environment, badge_style, look)
+    };
+    // The name keeps clear of Reload, the tree/flat switch and the find
+    // button at the right, with its badge and chevron: cut to fit, and
+    // said whole. `beside` is the find button's room, 2 apart. The menu's
+    // hover keeps 8 clear of the switch, and 2 of the find button, as the
+    // header's buttons are apart: the button's own 6 in keeps its
+    // magnifier clear.
+    let reload = if look.terminal { 0.0 } else { 28.0 + 2.0 };
+    let controls = rect.right() - 8.0 - reload - switch_width(ui, look);
+    let free_beside = |beside: Option<f32>| {
+        let taken = beside.map_or(8.0, |width| width + 2.0);
+        controls - taken - left - gap - glyph_width - 6.0
+    };
+    let find_room = |key: &Written, keycap: bool| find_width(ui, look, key, keycap) + 2.0;
+    // The find button gives way before the schema's name and its badge:
+    // its keycap goes where the whole name and the badge would not fit
+    // beside it, and the button goes where not even "…" and the badge fit
+    // beside the magnifier alone (with no schema shown yet, where the
+    // magnifier itself would not fit). Quick open's key still opens it.
+    let keycap = find.and_then(|(key, _)| {
+        // What the menu needs: whole, and at the least.
+        let (whole, least) = shown.map_or((0.0, 0.0), |schema| {
+            let badge = badge_of(schema).map_or(0.0, wide);
+            (measure(&display_safe(schema)) + badge, measure("…") + badge)
+        });
+        if whole <= free_beside(Some(find_room(key, true))) {
+            Some(true)
+        } else if least <= free_beside(Some(find_room(key, false))) {
+            Some(false)
+        } else {
+            None
+        }
+    });
+    let find = find.filter(|_| keycap.is_some());
+    let keycap = keycap.unwrap_or(false);
+    let beside = find.map(|(key, _)| find_room(key, keycap));
     // The schema: a menu of the others.
     if let Some(schema) = shown {
-        let (glyph_width, gap) = if look.terminal {
-            (8.0, 4.0)
-        } else {
-            (10.0, 4.0)
-        };
-        // The name keeps clear of Reload and the tree/flat switch at the
-        // right, with its badge and chevron: cut to fit, and said whole.
-        let reload = if look.terminal { 0.0 } else { 28.0 + 2.0 };
-        let free = rect.right()
-            - 8.0
-            - reload
-            - switch_width(ui, look)
-            - 8.0
-            - left
-            - gap
-            - glyph_width
-            - 6.0;
-        let measure = |text: &str| {
-            widgets::section_label(text, look, palette)
-                .layout(ui.ctx())
-                .width()
-        };
+        let free = free_beside(beside);
         let environment = badge_of(schema);
-        let wide = |environment| {
-            6.0 + crate::ui::workspace::env_badge_width(ui, environment, badge_style, look)
-        };
         // The badge goes where at least an ellipsis of the name fits beside
         // it. In a sidebar narrower than that, the menu's row and a screen
         // reader still say the environment.
@@ -1032,8 +1108,24 @@ fn schema_header(
             });
         }
     }
-    // Right to left, 8 in: Reload (macOS, 28 square), 2 apart, then the
-    // tree/flat switch.
+    // Right to left, 8 in: Reload (macOS, 28 square), 2 apart, the
+    // tree/flat switch, 2 apart, the find button. Tab reaches the find
+    // button after the schema picker, then Reload and the switch, in the
+    // order they are made.
+    if let Some((key, lit)) = find {
+        let width = find_width(ui, look, key, keycap);
+        let at = Rect::from_min_size(
+            pos2(controls - 2.0 - width, center - 14.0),
+            vec2(width, 28.0),
+        );
+        let find = Find { key, keycap, lit };
+        let (response, typed) = find_button(ui, tab, at, find, (locale, look, palette));
+        if let Some(typed) = typed {
+            actions.push(Action::QuickOpenTyped(typed));
+        } else if response.clicked() {
+            actions.push(Action::OpenQuickOpen);
+        }
+    }
     let mut right = rect.right() - 8.0;
     if !look.terminal {
         let refresh = Rect::from_min_size(pos2(right - 28.0, center - 14.0), vec2(28.0, 28.0));
diff --git a/src/ui/workspace.rs b/src/ui/workspace.rs
index 81988e7b..be2a76d4 100644
--- a/src/ui/workspace.rs
+++ b/src/ui/workspace.rs
@@ -214,11 +214,13 @@ pub fn show(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
 /// line edits the tree's filter in place.
 fn sidebar(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
     let paint = super::Paint::of(app);
-    let show_system = app.settings.show_system_schemas;
-    let agents = app.agents_here(tab);
+    let around = super::sidebar::Around {
+        show_system: app.settings.show_system_schemas,
+        agents: app.agents_here(tab),
+        quick_open: matches!(app.dialog, Some(crate::model::Dialog::QuickOpen(_))),
+    };
     if let Some(workspace) = crate::app::workspace_in_mut(&mut app.tabs, tab) {
-        let asked =
-            super::sidebar::show(ui, paint, tab, workspace, &app.keymap, show_system, agents);
+        let asked = super::sidebar::show(ui, paint, tab, workspace, &app.keymap, around);
         app.actions.extend(asked);
     }
 }
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test --locked --lib -- sidebar_find_tests attached_tests quick_open_tests tab_reaches_the_main_controls f6_steps_through_the_parts_of_the_window every_look_lays_out_at_small_and_large_sizes a_toolbar_too_narrow_for_its_menus_keeps_run_and_run_all the_menus_stay_in_reach_in_the_smallest_window_beside_the_widest_sidebar`
Expected: PASS. Then `assets/i18n/update.sh --check` (passes), and the three checks of "Before you start".

- [ ] **Step 5: Commit**

```bash
git add src/ui/sidebar.rs src/ui/sidebar_find_tests.rs src/ui/workspace.rs src/ui/keys.rs src/ui/focus.rs src/ui/quick_open_tests.rs src/ui/attached_tests.rs src/ui/mod.rs assets/i18n/tabletist.pot assets/i18n/ru.po assets/i18n/pt-BR.po docs/src/content/docs/browsing-data.md
git commit -m "Put quick open's way in in the sidebar's schema header"
```

---

### Task 2: Quick open's key over the Omarchy hints

The key hints under the Omarchy tree start with a line of their own: quick open's key as the keymap writes it, then "find any object". The other four hints wrap under it as before, and the box is three lines tall.

**Files:**
- Modify: `src/ui/sidebar.rs`, `src/ui/sidebar_find_tests.rs`, `src/ui/workspace.rs`, `src/ui/focus.rs`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`, `docs/src/content/docs/browsing-data.md`

- [ ] **Step 1: Write the failing test**

The line is painted, over the other hints, its key in the text colour while the grid has the keys and in the accent once the tree has them. The key comes from the keymap: `tests/keys.rs` refuses "ctrl+p" spelled in a test.

```diff
diff --git a/src/ui/sidebar_find_tests.rs b/src/ui/sidebar_find_tests.rs
index 2f3bf36f..5da326e0 100644
--- a/src/ui/sidebar_find_tests.rs
+++ b/src/ui/sidebar_find_tests.rs
@@ -1,10 +1,11 @@
 //! The sidebar's way into quick open: the find button in the schema
-//! header on macOS and Windows.
+//! header on macOS and Windows, and the line naming quick open's key over
+//! the terminal look's key hints.
 
 use egui::accesskit::Role;
 use egui::{Key, Modifiers};
 
-use crate::model::{ConnTabId, Dialog};
+use crate::model::{ConnTabId, Dialog, Pane};
 use crate::testing::{Harness, bookshop_objects, fixture_connection};
 use crate::theme::Look;
 
@@ -143,3 +144,34 @@ fn the_find_button_gives_way_in_a_narrow_sidebar() {
         );
     }
 }
+
+/// The terminal look has no find button: its `/` line stays, and the key
+/// hints under the tree start with quick open's key on a line of its own,
+/// in the text colour, and in the accent while the tree has the keys.
+#[test]
+fn the_terminal_hints_name_quick_open_first() {
+    let (mut harness, tab) = bookshop(Look::omarchy());
+    assert!(!harness.has("Find any object"));
+    harness.app.workspace_mut(tab).unwrap().pane = Pane::Grid;
+    harness.settle();
+    let palette = harness.app.palette;
+    // The line, as the keymap writes the key.
+    let key = harness.app.keymap.key(
+        crate::keymap::Layout::Omarchy,
+        crate::keymap::Command::FindObject,
+    );
+    let line = format!("{} find any object", key.as_str());
+    assert_eq!(harness.painted_color(&line), Some(palette.text));
+    // On a line of its own, over the other hints.
+    let hints = harness
+        .text_rects
+        .iter()
+        .find(|(text, _)| text.ends_with("export table"))
+        .map(|(_, rect)| *rect)
+        .expect("the other hints");
+    let first = harness.painted_rect(&line).expect("the line");
+    assert!(first.bottom() <= hints.top() + 0.5, "{first:?} {hints:?}");
+    harness.app.workspace_mut(tab).unwrap().pane = Pane::Tree;
+    harness.settle();
+    assert_eq!(harness.painted_color(&line), Some(palette.accent));
+}
```

- [ ] **Step 2: Run the test to see it fail**

Run: `cargo test --locked --lib -- sidebar_find_tests::the_terminal_hints_name_quick_open_first`

Expected: FAIL at the line's colour, `left: None`: nothing painted reads "ctrl+p find any object" yet.

- [ ] **Step 3: Paint the line**

`FIND_HINT` and the `find_hint` pair (`find_key` and the words), made beside `hints`; `terminal_footer` takes them and whether the tree has the keys, paints the line wrapped to the footer's width (none where the command has no key), then the hints under it; `FOOTER` is three lines. In a sidebar too narrow for the line on one row it wraps, and the hints under it move down; the footer's height stays fixed, as on `main`. The catalogs gain "find any object", and the website says the first line of the hints under the tree names quick open's key. Two doc comments catch up: `fn sidebar` in `src/ui/workspace.rs` names quick open's state, and `Region::Search` in `src/ui/focus.rs` reads "The sidebar's filter or find button" (the Redis sidebar's key filter claims it too).

```diff
diff --git a/assets/i18n/pt-BR.po b/assets/i18n/pt-BR.po
index f92cd55f..ca57d99e 100644
--- a/assets/i18n/pt-BR.po
+++ b/assets/i18n/pt-BR.po
@@ -11085,6 +11085,10 @@ msgstr "Este banco de dados não tem esquemas que você possa ver."
 msgid "filter objects"
 msgstr "filtrar objetos"
 
+#: src/ui/sidebar.rs
+msgid "find any object"
+msgstr "localizar qualquer objeto"
+
 #: src/ui/sidebar.rs
 msgid "hide"
 msgstr "ocultar"
diff --git a/assets/i18n/ru.po b/assets/i18n/ru.po
index cf2b4446..5f07331c 100644
--- a/assets/i18n/ru.po
+++ b/assets/i18n/ru.po
@@ -11216,6 +11216,10 @@ msgstr "В этой базе данных нет схем, которые вам
 msgid "filter objects"
 msgstr "фильтр объектов"
 
+#: src/ui/sidebar.rs
+msgid "find any object"
+msgstr "найти любой объект"
+
 #: src/ui/sidebar.rs
 msgid "hide"
 msgstr "скрыть"
diff --git a/assets/i18n/tabletist.pot b/assets/i18n/tabletist.pot
index cd7ecf7b..3c0b5df9 100644
--- a/assets/i18n/tabletist.pot
+++ b/assets/i18n/tabletist.pot
@@ -10752,6 +10752,10 @@ msgstr ""
 msgid "hide"
 msgstr ""
 
+#: src/ui/sidebar.rs
+msgid "find any object"
+msgstr ""
+
 #: src/ui/sidebar.rs
 msgid "Server off"
 msgstr ""
diff --git a/docs/src/content/docs/browsing-data.md b/docs/src/content/docs/browsing-data.md
index eb8d7a82..695d7277 100644
--- a/docs/src/content/docs/browsing-data.md
+++ b/docs/src/content/docs/browsing-data.md
@@ -20,7 +20,7 @@ also list them flat, with full names.
 
 Quick open (:key[Mod+P]{omarchy="Ctrl+P"}) finds any
 table or view by name without the sidebar, in this connection or in every
-open one. :look[On macOS and Windows the magnifier beside the sidebar's schema opens it (with the key beside it where there is room), and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list.]{all}:look[The magnifier beside the sidebar's schema opens it (with the key beside it where there is room), and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win linux}:look[In the sidebar, `/` filters its list.]{omarchy}
+open one. :look[On macOS and Windows the magnifier beside the sidebar's schema opens it (with the key beside it where there is room), and `>` typed first lists the commands instead (and, with a word after it, the settings); in the Omarchy look `/` in the sidebar filters its list, and the first line of the key hints under the tree names quick open's key.]{all}:look[The magnifier beside the sidebar's schema opens it (with the key beside it where there is room), and `>` typed first lists the commands instead (and, with a word after it, the settings).]{mac win linux}:look[In the sidebar, `/` filters its list, and the first line of the key hints under the tree names quick open's key.]{omarchy}
 
 System schemas such as `pg_catalog` and `information_schema` are hidden.
 [A setting](/tabletist/settings-file/)
diff --git a/src/ui/focus.rs b/src/ui/focus.rs
index 5adb03df..25e12eed 100644
--- a/src/ui/focus.rs
+++ b/src/ui/focus.rs
@@ -82,7 +82,7 @@ fn regions_id() -> Id {
 pub enum Region {
     /// The connection bar: Connections, then a chip for each connection.
     Header,
-    /// The sidebar's filter (Omarchy) or find button (macOS and Windows).
+    /// The sidebar's filter or find button.
     Search,
     /// The object tree.
     Tree,
diff --git a/src/ui/sidebar.rs b/src/ui/sidebar.rs
index ca037082..50ea9bfa 100644
--- a/src/ui/sidebar.rs
+++ b/src/ui/sidebar.rs
@@ -243,8 +243,10 @@ pub fn show(
             label.say(paint.locale).into_owned(),
         )
     });
-    // Quick open's key, on the find button (macOS and Windows).
+    // Quick open's key: on the find button (macOS and Windows), or on the
+    // terminal look's line over the hints.
     let find_key = keymap.key(layout, Command::FindObject);
+    let find_hint = (find_key.clone(), FIND_HINT.say(paint.locale).into_owned());
     let sql_key = keymap.key(layout, Command::NewSqlTab);
     let history_key = keymap.key(layout, Command::History);
     // The Agents entry, where agents can reach the app: what it says, and
@@ -543,7 +545,7 @@ pub fn show(
             });
             let skin = (locale, &look, &palette);
             if look.terminal {
-                terminal_footer(ui, full, &hints, &look, &palette);
+                terminal_footer(ui, full, (&find_hint, &hints, keys), &look, &palette);
                 if let Some((here, key)) = &agents {
                     agents_line(ui, full, tab, (here, key, agents_front), skin, &mut actions);
                 }
@@ -585,22 +587,43 @@ const HINTS: [(Command, Msgid); 4] = [
     (Command::Export, msgid("export table")),
 ];
 
-/// The terminal footer's padding (8 above and below, 12 at the sides), and
-/// its height for two lines.
-const FOOTER: f32 = 8.0 + 2.0 * 15.0 + 8.0 + 1.0;
+/// What quick open's key does, on the line over the terminal look's hints.
+const FIND_HINT: Msgid = msgid("find any object");
 
-/// The sidebar's key hints, with a rule above: keys in the text colour,
-/// the rest muted, wrapping as words do.
+/// The terminal footer's padding (8 above and below, 12 at the sides), and
+/// its height for three lines: quick open's, then the hints' two.
+const FOOTER: f32 = 8.0 + 3.0 * 15.0 + 8.0 + 1.0;
+
+/// The sidebar's key hints, with a rule above: quick open's key on a line
+/// of its own, then the others, wrapping as words do. Keys in the text
+/// colour, the rest muted; quick open's key in the accent while the tree
+/// has the keys.
 fn terminal_footer(
     ui: &mut egui::Ui,
     full: Rect,
-    hints: &[(Written, String); 4],
+    (find, hints, keys): (&(Written, String), &[(Written, String); 4], bool),
     look: &Look,
     palette: &Palette,
 ) {
     let top = full.bottom() - FOOTER;
     widgets::hline(ui, full.x_range(), top + 0.5, palette.outline);
     let role = TextRole::OCaption;
+    let (find_key, find_label) = find;
+    let key_ink = if keys { palette.accent } else { palette.text };
+    let at = pos2(full.left() + 12.0, top + 1.0 + 8.0);
+    // No line for a command with no key.
+    let below = if find_key.as_str().is_empty() {
+        0.0
+    } else {
+        let first = Text::new(look)
+            .add(role, find_key, key_ink)
+            .space(role, " ")
+            .add(role, find_label, palette.dim)
+            .wrap(full.width() - 24.0)
+            .layout(ui.ctx());
+        first.paint(ui.painter(), at);
+        first.height()
+    };
     let mut text = Text::new(look);
     for (index, (key, label)) in hints.iter().enumerate() {
         if index > 0 {
@@ -619,7 +642,7 @@ fn terminal_footer(
     }
     text.wrap(full.width() - 24.0)
         .layout(ui.ctx())
-        .paint(ui.painter(), pos2(full.left() + 12.0, top + 1.0 + 8.0));
+        .paint(ui.painter(), pos2(at.x, at.y + below));
 }
 
 /// The room under the tree for the SQL Editor button (macOS and standard):
diff --git a/src/ui/workspace.rs b/src/ui/workspace.rs
index be2a76d4..7c07f255 100644
--- a/src/ui/workspace.rs
+++ b/src/ui/workspace.rs
@@ -210,8 +210,8 @@ pub fn show(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
 }
 
 /// The sidebar, handed its workspace, the keymap, whether the system's
-/// schemas are listed and what its Agents entry says: its terminal filter
-/// line edits the tree's filter in place.
+/// schemas are listed, what its Agents entry says and whether quick open
+/// shows: its terminal filter line edits the tree's filter in place.
 fn sidebar(app: &mut App, ui: &mut egui::Ui, tab: ConnTabId) {
     let paint = super::Paint::of(app);
     let around = super::sidebar::Around {
```

- [ ] **Step 4: Run the tests to see them pass**

Run: `cargo test --locked --lib -- sidebar_find_tests` and `cargo test --locked --test keys`
Expected: PASS. Then `assets/i18n/update.sh --check` (passes), and the three checks of "Before you start".

- [ ] **Step 5: Commit**

```bash
git add src/ui/sidebar.rs src/ui/sidebar_find_tests.rs src/ui/workspace.rs src/ui/focus.rs assets/i18n/tabletist.pot assets/i18n/ru.po assets/i18n/pt-BR.po docs/src/content/docs/browsing-data.md
git commit -m "Name quick open's key over the Omarchy sidebar's hints"
```

---

## After the plan

- The website's screenshots still show the old field; they are retaken with the next round of site pictures (`website-screenshots-recipe`).
- By hand, on macOS and Windows: ⌘P/Ctrl+P lights the button; Tab from the schema menu reaches it; a letter typed on it lands in quick open.
