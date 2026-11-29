# Copy one part of a JSON value, or its path, by key (#370), run 2: the keyboard

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The row panel's JSON tree takes the keyboard. Right (`l` in Omarchy) on a JSON field steps into its tree. There the keys move by line and fold, copy the line's value or its path, and open the line's menu (Shift+F10). Esc goes back to the field.

**Architecture:**
- **The keymap** (`crates/tabletist-core/src/keymap.rs`) has a new condition, `When::JsonTree`, and seven commands in the `Inspector` scope:
  - `EnterJson`, on the field;
  - `MoveInJson`, `StepInJson`, `FoldJsonNode`, `CopyJsonValue`, `CopyJsonPath` and `OpenJsonMenu`, which hold `when(JsonTree)`.

  A binding with a condition takes its key before the same key of its scope with none, so in the tree `yy`, `j`, `l` and `za` are the tree's, not the field's.
- **The tree** (`src/ui/json_view.rs`) is one keyboard stop, `tree_stop(field_stop)`. It is focusable only while it has the keys, so Tab never reaches it.
  - Keys are left for it as `Ask`s in egui temporary data (`json_view::ask`), and it answers them as it is drawn.
  - Its cursor (a `Spot`: a node's place, and whether it is on the closing line) and the lines it drew last frame (`Seen`) are kept under the document's id. So the cursor is kept for the row, and another row's document gives the keys back to the field.
  - The cursor's line takes the sidebar's 2 px accent ring.
  - A screen reader hears the stop as a `Tree` whose active descendant is the cursor's line. Each line is a `TreeItem` with its level, whether it is expanded, and its path as its description.
- **The keys handler** (`src/ui/keys.rs`):
  - `json_keys` reads the tree's chords (the arrows, Home, End, the copy chords, Shift+F10, Esc) before the field's and the grid's, which share some of them.
  - The letters read `yy`, `yp`, `j`, `k`, `gg`, `G`, `h`, `l` and `za` with `When::JsonTree` holding.
  - A copy chord leaves text selected in a label to egui.
- **The panel** (`src/ui/row_panel.rs`) passes the field's stop to the tree where the field takes the keys. `focused_field` counts the tree as its field's.
- **Hints:**
  - The menu's items name their keys (`menu::Item::hint`).
  - A menu a key opens stands under its line (`menu::context_at`), gives its first item the keys, and gives them back to the tree as it closes.
  - Omarchy's field hint is `l tree · za fold`, and inside the tree its status line reads `j/k line · h/l fold · yy value · yp path · esc field` (`pane_hints::json_tree`).

**Tech Stack:** Rust, egui (headless tests through `src/testing.rs`), gettext catalogs (`assets/i18n`).

**Base:** `b5d82df5` on branch `claude/github-issue-370-keys`. That is run 1's branch (`claude/github-issue-370-bfcf97`, PR #400) plus the spec, `docs/superpowers/specs/2026-11-29-json-copy-part-keys-design.md`. Run 1 is not merged yet. Rebase this branch onto `main` once #400 is in.

---

## What was decided

On 2026-11-29 Igor picked these, the recommended option each time:

| Question | Decision |
| --- | --- |
| How the keys get into the tree on macOS and Windows | **Right** on a JSON field steps into its tree, on its first line. Inside, Up and Down move by line, and Left and Right fold or climb, as in the sidebar. Left on the root, or Esc, goes back to the field. |
| The copy chords on macOS and Windows | **⌘C** copies the line's value, **⌥⌘C** its path (Finder's Copy as Pathname). On Windows, **Ctrl+C** and **Ctrl+Shift+C** (Explorer's Copy as path). |
| The Omarchy keys | **`l`** on the field goes in, and `h` or `esc` goes back. `j`/`k` move, `za` folds the line's node, **`yy`** copies the value and **`yp`** the path. |
| A key for the line's menu | **Shift+F10** on macOS and Windows; Up, Down and Enter pick from it. Omarchy has none: its yanks do both. |

Then Igor approved the design as presented ("Looks right"), with the three points put up for a yes:
- the path key on the root says "The whole document has no path";
- `no_windows_key_is_f10` refuses only F10 on its own;
- Omarchy's JSON field hint becomes `l tree · za fold`.

Canvas (version 233), on the Table and editing page in the section "Copy part of a JSON value":
- **"macOS – Copy part of a JSON value, by key (#370)"** (`MacJsonKeys`) draws:
  - the field with the keys, then the tree with the ring on its root;
  - the moves;
  - the three toasts;
  - the ⇧F10 menu with its keys;
  - the keys for macOS and Windows;
  - a dark Windows crop.
- **"Omarchy – Copy part of a JSON value, by key (#370)"** (`OmarchyJsonKeys`) draws:
  - the field's new hint;
  - the ring, and the status line's hints;
  - the keys;
  - the status-line messages;
  - the picker with its keys.

### Where this plan departs from the spec or the canvas

| The spec or the canvas | Built | Why |
| --- | --- | --- |
| Each line is a tree item "named by the node's path and value", and a closing line adds "end" | Each line is a `TreeItem` whose value is its text, as egui gives a label its text, with the path as its description (`meta.plan`, `meta.seats, end`) | egui puts a label's text in its value. A label in its name would hide the text that screen readers, and the tests that find a line by what it reads, go by. A reader says both. |
| `za` folds "the line's node" | On a value's line, `za` folds the node around it, and the keys go to that node's line | Vim's `za` folds the fold the cursor is in. A value has no fold of its own. |
| One `MoveInJson` for the moves | `MoveInJson` (Up, Down, Home, End; `j`, `k`, `gg`, `G`) and `StepInJson` (Left, Right; `h`, `l`) | So the status line can say `j/k line · h/l fold`, each with its own key. |
| "A key the person set in Settings › Keyboard shows" in the menu | The tree's keys can't be set there. Settings › Keyboard lists them as fixed while a condition holds, as it does every key with one. Only `EnterJson` (Right, `l`) can be set | A binding with a `When` is fixed by the keymap's own rule (`keymap::fixed`). |
| The drag-selection test "settles it, and this run fixes it if it fails" | It failed: ⌘C copied the field's cell. The copy chord now leaves text selected in a label to egui | The keys handler took the window's copy for the grid whatever was selected. |
| Omarchy's field hint had `za fold · v y copy`, written in English in the code | `l tree · za fold`, its words through the catalogs (`tree` and `fold` were there already). The panel's `copy_key` flag goes, as nothing reads it now | The hint names keys that work there. |
| The canvas draws the picker's keys muted | The keys are in the accent, before nothing, as Omarchy's menus write keys (`menu::Item::hint`) | The menu row's own style. |

## Files

- `crates/tabletist-core/src/keymap.rs`, `src/menu/tests.rs`: Task 1.
- `src/ui/json_view.rs`, `src/ui/keys.rs`, `src/ui/menu.rs`, `src/ui/row_panel.rs`, `src/ui/pane_hints.rs`, `src/ui/workspace.rs`, `src/ui/mod.rs` (the headless tests), `assets/i18n/*`: Task 2.
- `docs/_reference/keyboard-shortcuts.md`, `docs/_guide/omarchy.md`, `docs/_guide/browsing-data.md`: Task 3.

The commands below run from the worktree root with `~/.cargo/bin/cargo` (the mise shim fails here). The full check is:

```bash
~/.cargo/bin/cargo fmt --all --check
~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist ~/.cargo/bin/cargo test --locked --workspace --all-targets --no-fail-fast
RUSTDOCFLAGS='-D warnings' ~/.cargo/bin/cargo doc --locked --workspace --no-deps
assets/i18n/update.sh --check
```

---

### Task 1: The keymap gives the tree its keys

**Files:** Modify `crates/tabletist-core/src/keymap.rs`, `src/menu/tests.rs`.

- [ ] **Step 1: Write the failing tests**

In Omarchy's `Inspector` scope, each key must read as the tree's command while `JsonTree` holds, and as the field's otherwise:
- `yy`: `CopyJsonValue` or `YankRow`;
- `j`: `MoveInJson` or `MoveField`;
- `l`: `StepInJson` or `EnterJson`;
- `za`: `FoldJsonNode` or `FoldDocuments`.

`yp` and `G` are the tree's too. The chords are `cmd+c` and `cmd+alt+c` on a Mac and `cmd+shift+c` on Windows (Mod), `shift+f10` on both, none in Omarchy, and `right` on the field.

The F10 test refuses F10 alone, and finds Shift+F10 on `OpenJsonMenu`:

````diff
diff --git a/crates/tabletist-core/src/keymap.rs b/crates/tabletist-core/src/keymap.rs
--- a/crates/tabletist-core/src/keymap.rs
+++ b/crates/tabletist-core/src/keymap.rs
@@ -5134,6 +5134,47 @@
     }
 
     #[test]
+    fn a_json_trees_keys_come_before_its_fields_while_it_has_them() {
+        let keymap = Keymap::default();
+        let in_tree = |when: When| when == When::JsonTree;
+        let on_field = |_: When| false;
+        let typed = |holds: &dyn Fn(When) -> bool, keys: &str| {
+            keymap.typed(Layout::Omarchy, Scope::Inspector, holds, keys)
+        };
+        for (keys, tree, field) in [
+            ("yy", Command::CopyJsonValue, Command::YankRow),
+            ("j", Command::MoveInJson, Command::MoveField),
+            ("l", Command::StepInJson, Command::EnterJson),
+            ("za", Command::FoldJsonNode, Command::FoldDocuments),
+        ] {
+            assert_eq!(typed(&in_tree, keys), Typed::Command(tree), "{keys}");
+            assert_eq!(typed(&on_field, keys), Typed::Command(field), "{keys}");
+        }
+        assert_eq!(typed(&in_tree, "yp"), Typed::Command(Command::CopyJsonPath));
+        assert_eq!(typed(&in_tree, "G"), Typed::Command(Command::MoveInJson));
+        // The chords: Finder's and Explorer's copy of a path, and Windows'
+        // key for a context menu, which the terminal look has no need of.
+        let chords = |layout, command| -> Vec<&str> {
+            keymap
+                .chords_now(layout, command, Scope::Inspector, true)
+                .collect()
+        };
+        assert_eq!(chords(Layout::Mac, Command::CopyJsonValue), ["cmd+c"]);
+        assert_eq!(chords(Layout::Mac, Command::CopyJsonPath), ["cmd+alt+c"]);
+        assert_eq!(
+            chords(Layout::Windows, Command::CopyJsonPath),
+            ["cmd+shift+c"]
+        );
+        assert_eq!(chords(Layout::Mac, Command::OpenJsonMenu), ["shift+f10"]);
+        assert_eq!(
+            chords(Layout::Windows, Command::OpenJsonMenu),
+            ["shift+f10"]
+        );
+        assert!(chords(Layout::Omarchy, Command::OpenJsonMenu).is_empty());
+        assert_eq!(chords(Layout::Mac, Command::EnterJson), ["right"]);
+    }
+
+    #[test]
     fn every_command_has_its_keys_or_none_on_purpose() {
         let keymap = Keymap::default();
         for command in Command::ALL {
diff --git a/src/menu/tests.rs b/src/menu/tests.rs
--- a/src/menu/tests.rs
+++ b/src/menu/tests.rs
@@ -1302,12 +1302,17 @@
 }
 
 #[test]
-fn no_windows_key_is_f10() {
+fn no_windows_key_is_f10_alone() {
     // With a menu, Windows opens it on F10 (and on a lone Alt, which the
-    // keymap cannot spell).
-    for (command, _, key) in windows_strokes() {
-        assert_ne!(key, Key::F10, "{command:?}");
-    }
+    // keymap cannot spell). Shift+F10 is its key for a context menu.
+    for (command, mods, key) in windows_strokes() {
+        assert!(key != Key::F10 || mods != Mods::default(), "{command:?}");
+    }
+    let shift = Mods {
+        shift: true,
+        ..Mods::default()
+    };
+    assert!(windows_strokes().contains(&(Command::OpenJsonMenu, shift, Key::F10)));
 }
 
 #[test]
````

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-core --lib a_json_trees_keys`

Expected: they don't compile yet, for want of the commands and the condition:

```text
error[E0599]: no variant, associated function, or constant named `JsonTree` found for enum `keymap::When` in the current scope
error[E0599]: no variant, associated function, or constant named `CopyJsonValue` found for enum `keymap::Command` in the current scope
error[E0599]: no variant, associated function, or constant named `MoveInJson` found for enum `keymap::Command` in the current scope
error[E0599]: no variant, associated function, or constant named `StepInJson` found for enum `keymap::Command` in the current scope
error[E0599]: no variant, associated function, or constant named `EnterJson` found for enum `keymap::Command` in the current scope
error[E0599]: no variant, associated function, or constant named `FoldJsonNode` found for enum `keymap::Command` in the current scope
error[E0599]: no variant, associated function, or constant named `CopyJsonPath` found for enum `keymap::Command` in the current scope
error[E0599]: no variant, associated function, or constant named `OpenJsonMenu` found for enum `keymap::Command` in the current scope
error: could not compile `tabletist-core` (lib test) due to 15 previous errors
```

- [ ] **Step 3: Add the condition, the commands and their keys**

````diff
diff --git a/crates/tabletist-core/src/keymap.rs b/crates/tabletist-core/src/keymap.rs
--- a/crates/tabletist-core/src/keymap.rs
+++ b/crates/tabletist-core/src/keymap.rs
@@ -295,6 +295,9 @@
     /// keys that move among the matches, open one and clear the search are
     /// read then, and only then.
     StartSearch,
+    /// A line of the row panel's JSON tree has the keys: its own keys
+    /// come before the field's.
+    JsonTree,
 }
 
 /// The mode a chord holds in: with the keyboard in a text field (insert),
@@ -573,6 +576,13 @@
     PreviousRow = "previous_row",
     NextRow = "next_row",
     FoldDocuments = "fold_documents",
+    EnterJson = "enter_json",
+    MoveInJson = "move_in_json",
+    StepInJson = "step_in_json",
+    FoldJsonNode = "fold_json_node",
+    CopyJsonValue = "copy_json_value",
+    CopyJsonPath = "copy_json_path",
+    OpenJsonMenu = "open_json_menu",
     EditCell = "edit_cell",
     ReplaceCell = "replace_cell",
     CommitDown = "commit_down",
@@ -1063,6 +1073,13 @@
             C::PreviousRow => info(msgid("Previous row in inspector"), INSPECTOR_ROWS, Editing),
             C::NextRow => info(msgid("Next row in inspector"), INSPECTOR_ROWS, Editing),
             C::FoldDocuments => info(msgid("Fold the documents"), "", Editing),
+            C::EnterJson => info(msgid("Go into a JSON value's tree"), "", Editing),
+            C::MoveInJson => info(msgid("Move by line in a JSON tree"), "", Editing),
+            C::StepInJson => info(msgid("Fold, or go in or up, in a JSON tree"), "", Editing),
+            C::FoldJsonNode => info(msgid("Fold the JSON line's node"), "", Editing),
+            C::CopyJsonValue => info(msgid("Copy the JSON line's value"), "", Editing),
+            C::CopyJsonPath => info(msgid("Copy the JSON line's path"), "", Editing),
+            C::OpenJsonMenu => info(msgid("Open the JSON line's menu"), "", Editing),
             C::EditCell => info(msgid("Edit cell"), "Edit cell", Editing),
             C::ReplaceCell => info(msgid("Edit cell from nothing"), "Edit cell", Editing),
             C::CommitDown => info(msgid("Commit cell and move down"), COMMIT, Editing),
@@ -2028,6 +2045,58 @@
             NONE,
             keys(&[k("za")]),
         ),
+        // The row panel's JSON tree: Right (`l`) on its field goes in, and
+        // there its own keys come before the field's.
+        bind(
+            C::EnterJson,
+            INSPECTOR,
+            keys(&[k("right")]),
+            keys(&[k("l"), k("right")]).shown("l"),
+        ),
+        bind(
+            C::MoveInJson,
+            INSPECTOR,
+            keys(&[k("up"), k("down"), k("home"), k("end")]),
+            keys(&[
+                k("j"),
+                k("k"),
+                k("gg"),
+                k("G"),
+                k("up"),
+                k("down"),
+                k("home"),
+                k("end"),
+            ])
+            .shown("j/k"),
+        )
+        .when(When::JsonTree),
+        bind(
+            C::StepInJson,
+            INSPECTOR,
+            keys(&[k("left"), k("right")]),
+            keys(&[k("h"), k("l"), k("left"), k("right")]).shown("h/l"),
+        )
+        .when(When::JsonTree),
+        bind(C::FoldJsonNode, INSPECTOR, NONE, keys(&[k("za")])).when(When::JsonTree),
+        // As a Mac's Finder copies a path (Copy as Pathname), and Windows'
+        // Explorer (Copy as path).
+        bind(
+            C::CopyJsonValue,
+            INSPECTOR,
+            keys(&[k("cmd+c")]),
+            keys(&[k("yy")]),
+        )
+        .when(When::JsonTree),
+        bind(
+            C::CopyJsonPath,
+            INSPECTOR,
+            keys(&[k("cmd+alt+c")]),
+            keys(&[k("yp")]),
+        )
+        .when(When::JsonTree)
+        .windows(keys(&[k("cmd+shift+c")])),
+        // Windows' key for a context menu: egui has none for the menu key.
+        bind(C::OpenJsonMenu, INSPECTOR, keys(&[k("shift+f10")]), NONE).when(When::JsonTree),
         bind(
             C::EditCell,
             GRID,
@@ -4244,7 +4313,7 @@
 }
 
 /// The commands whose key says which way to go.
-const DIRECTIONS: [Command; 9] = [
+const DIRECTIONS: [Command; 11] = [
     Command::MoveRow,
     Command::MoveColumn,
     Command::MovePage,
@@ -4254,6 +4323,8 @@
     Command::MoveInAgentSessions,
     Command::MoveInHistory,
     Command::MoveInStructure,
+    Command::MoveInJson,
+    Command::StepInJson,
 ];
 
 /// The commands read where nothing asks the keymap for another key.
````

- [ ] **Step 4: Run them to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-core --lib keymap`

Expected:

```text
test result: ok. 58 passed; 0 failed; 0 ignored; 0 measured; 1130 filtered out; finished in 0.03s
```

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib -- menu::tests::no_windows_key`

Expected:

```text
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 3213 filtered out; finished in 0.00s
```

- [ ] **Step 5: Run the full check**

Expected: every step passes but the last: `assets/i18n/update.sh --check` says `ru.po` is out of date, as the new commands' names are not in the catalogs yet. Task 2's Step 4 makes them, with the tree's own messages. Nothing answers the new keys yet.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/keymap.rs src/menu/tests.rs
git commit -m "Give the row panel's JSON tree keys of its own in the keymap"
```

### Task 2: The tree takes the keys

**Files:** Modify `src/ui/json_view.rs`, `src/ui/keys.rs`, `src/ui/menu.rs`, `src/ui/row_panel.rs`, `src/ui/pane_hints.rs`, `src/ui/workspace.rs`, `src/ui/mod.rs`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`.

- [ ] **Step 1: Write the failing tests**

Every test runs on the fake connection (SQLite), with `users` opened to edit, `meta` = `{"plan":"pro","seats":[3,4]}` on the first of two rows, and the keyboard on its `meta` field (`json_field`). Each is in every look unless it says otherwise. `json_key` presses each key as the look writes it.

**Getting in and out** (`the_keys_go_into_a_json_fields_tree_and_back`):
- Right goes in, with the ring on `{`.
- Esc goes to the field, and a second Esc to the grid.
- Left on the open root folds it, and on the folded root goes to the field.

**A field that is no tree** (`a_field_whose_value_is_no_json_tree_takes_no_way_into_one`): Right on `email` leaves the keys there.

**Moving** (`the_keys_move_by_line_through_a_json_tree_and_fold_it`):
- Down rings each of the seven lines, closing ones included, and stops at `}`.
- Up, Home and End (`gg` and `G`) go where they say.
- Right on `"seats": [` goes to `3,`. Left goes back up, and then folds the array.
- Right unfolds the array.
- In Omarchy, `za` on `3,` folds `seats`, and again unfolds it.

**Copying** (`a_json_trees_keys_copy_a_lines_value_or_its_path`):
- `pro`, then `meta->>'$.plan'`, each with its toast.
- From the closing `]`, `[3,4]` and then `meta->'$.seats'`.
- On the root the path key copies nothing and says "The whole document has no path".
- Omarchy's `yy` yanks no row.

**The menu by key**, in the desktop looks (`shift_f10_opens_a_json_lines_menu_whose_items_name_their_keys`):
- Shift+F10 opens the line's menu. The line is tinted, Copy value has the keys, and both items' keys are painted.
- Down and Enter copy the path, and the keys go back to the tree.
- Esc closes the menu and leaves the ring on the line.

**Omarchy's picker** (`the_terminal_looks_json_picker_names_the_yanks`): it paints `yy` and `yp`.

**Another row** (`the_keys_leave_a_json_tree_when_another_row_shows`): selecting it gives the keys back to the field. Back on the first row, Right lands on the root.

**A drag selection**, in the desktop looks (`text_selected_in_a_json_line_copies_as_that_text`): a selection across a line copies as that text.

**A screen reader** (`a_screen_reader_hears_the_json_line_the_keys_are_on`):
- The tree's active descendant is a `TreeItem` that reads `"plan": "pro",`, with `meta.plan` and level 2.
- `]` is described `meta.seats, end`, and `"seats": [` is expanded.

**Omarchy's hints** (`the_terminal_looks_json_field_and_tree_name_their_keys`): `l tree · za fold` on the field, and the status line's five hints in the tree.

Run 1's `right_click_line` now finds a line as a `TreeItem`. `the_terminal_panel_offers_a_result_row_no_copy_key` becomes `…_no_way_into_its_json_tree`: a table's editable row offers `l tree · za fold`, and a result's row `za fold`.

````diff
diff --git a/src/ui/mod.rs b/src/ui/mod.rs
--- a/src/ui/mod.rs
+++ b/src/ui/mod.rs
@@ -7051,23 +7051,19 @@
     }
 
     #[test]
-    fn the_terminal_panel_offers_a_result_row_no_copy_key() {
+    fn the_terminal_panel_offers_a_result_row_no_way_into_its_json_tree() {
         let hints = |harness: &Harness| -> Vec<String> {
             let painted = harness.painted.iter();
             painted
                 .map(|(text, _)| text.clone())
-                .filter(|text| text.starts_with("za fold"))
+                .filter(|text| text.ends_with("za fold"))
                 .collect()
         };
-        let mut harness = Harness::new();
-        harness.set_look(crate::theme::Look::omarchy());
-        // The first row's `meta` is a document, with its keys beside it.
-        let tab = with_page(&mut harness);
-        harness.click("Row 1");
-        harness.settle();
-        assert_eq!(hints(&harness), ["za fold · v y copy"]);
-        // `y` copies from a table's grid only: a result's row does not
-        // offer it.
+        // A table's row, whose `meta` is a document: its keys beside it.
+        let look = crate::theme::Look::omarchy();
+        let (mut harness, tab, _) = json_field(look, r#"{"plan":"pro"}"#);
+        assert_eq!(hints(&harness), ["l tree · za fold"]);
+        // A result's row takes no keys: it offers no way into the tree.
         with_sql_result(&mut harness, tab, 3);
         harness.click("Row 1");
         harness.settle();
@@ -8731,7 +8727,7 @@
     /// reads `line`.
     fn right_click_line(harness: &mut Harness, line: &str) {
         let tree = harness.settle();
-        let at = crate::testing::bounds(&tree, line, egui::accesskit::Role::Label)
+        let at = crate::testing::bounds(&tree, line, egui::accesskit::Role::TreeItem)
             .unwrap_or_else(|| panic!("no line reads {line:?}"))
             .center();
         let button = |pressed| egui::Event::PointerButton {
@@ -8872,6 +8868,450 @@
         assert!(harness.has(r#""plan": "max""#));
         assert!(!egui::Popup::is_any_open(&harness.ctx));
         assert!(!harness.has("Copy value"));
+    }
+
+    /// users opened to edit, `meta` set to `json` on the first of two
+    /// rows, with the keyboard on that row's `meta` field.
+    fn json_field(
+        look: crate::theme::Look,
+        json: &str,
+    ) -> (Harness, crate::model::ConnTabId, crate::model::TabId) {
+        let mut harness = Harness::new();
+        harness.set_look(look);
+        let tab = harness.connect_fake_as(false);
+        harness.app.apply(Action::OpenObject {
+            tab,
+            object: tabletist_db::ObjectRef::new("main", "users"),
+            kind: tabletist_db::ObjectKind::Table,
+            pin: true,
+        });
+        harness.answer_structure(crate::testing::fixture_structure());
+        let mut page = crate::testing::page(2, false);
+        page.rows[0][2] = tabletist_db::Value::Text(json.into());
+        page.rows[1][2] = tabletist_db::Value::Text(r#"{"plan":"max"}"#.into());
+        harness.answer_rows(page);
+        let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
+        focus_grid(&mut harness, tab);
+        select(&mut harness, tab, id, (0, 2));
+        focus_field(&mut harness, tab, id, 2);
+        (harness, tab, id)
+    }
+
+    /// Whether the `meta` field's tree has the keys.
+    fn in_tree(harness: &Harness, tab: crate::model::ConnTabId, id: crate::model::TabId) -> bool {
+        let stop = crate::ui::row_panel::field_stop(tab, id, 2);
+        crate::ui::json_view::has_keys(&harness.ctx, stop)
+    }
+
+    /// Whether the line of a document that reads `line` has the ring of
+    /// the line the keys are on.
+    fn line_ringed(harness: &Harness, line: &str) -> bool {
+        let accent = harness.app.palette.accent;
+        let text = harness
+            .painted_rect(line)
+            .unwrap_or_else(|| panic!("nothing painted reads {line:?}"));
+        harness.outlines.iter().any(|(rect, stroke)| {
+            stroke.color == accent && stroke.width == 2.0 && rect.contains(text.center())
+        })
+    }
+
+    /// What a test asks of a JSON tree by key.
+    #[derive(Clone, Copy)]
+    enum JsonKey {
+        Up,
+        Down,
+        First,
+        Last,
+        /// Into the tree from its field, unfold, or to a first child.
+        Right,
+        Left,
+        Back,
+        Value,
+        Path,
+    }
+
+    /// Presses `key` as the look writes it: the arrows, Home, End and the
+    /// copy chords, or the terminal look's letters.
+    fn json_key(harness: &mut Harness, key: JsonKey) {
+        let terminal = harness.app.look.terminal;
+        let mac = crate::keymap::Layout::of(&harness.app.look) == crate::keymap::Layout::Mac;
+        let none = Modifiers::NONE;
+        match (key, terminal) {
+            (JsonKey::Up, false) => harness.press(Key::ArrowUp, none),
+            (JsonKey::Up, true) => type_key(harness, Key::K, "k"),
+            (JsonKey::Down, false) => harness.press(Key::ArrowDown, none),
+            (JsonKey::Down, true) => type_key(harness, Key::J, "j"),
+            (JsonKey::First, false) => harness.press(Key::Home, none),
+            (JsonKey::First, true) => {
+                type_key(harness, Key::G, "g");
+                type_key(harness, Key::G, "g");
+            }
+            (JsonKey::Last, false) => harness.press(Key::End, none),
+            (JsonKey::Last, true) => type_key(harness, Key::G, "G"),
+            (JsonKey::Right, false) => harness.press(Key::ArrowRight, none),
+            (JsonKey::Right, true) => type_key(harness, Key::L, "l"),
+            (JsonKey::Left, false) => harness.press(Key::ArrowLeft, none),
+            (JsonKey::Left, true) => type_key(harness, Key::H, "h"),
+            (JsonKey::Back, _) => harness.press(Key::Escape, none),
+            (JsonKey::Value, false) => harness.copy(false),
+            (JsonKey::Value, true) => {
+                type_key(harness, Key::Y, "y");
+                type_key(harness, Key::Y, "y");
+            }
+            // ⌥⌘C on a Mac, Ctrl+Shift+C on Windows: the window's copy.
+            (JsonKey::Path, false) if mac => {
+                harness.settle();
+                let held = Modifiers {
+                    alt: true,
+                    ..Modifiers::COMMAND
+                };
+                harness.frame(vec![egui::Event::ModifiersChanged(held), egui::Event::Copy]);
+                harness.frame(vec![egui::Event::ModifiersChanged(none)]);
+                harness.settle();
+            }
+            (JsonKey::Path, false) => harness.copy(true),
+            (JsonKey::Path, true) => {
+                type_key(harness, Key::Y, "y");
+                type_key(harness, Key::P, "p");
+            }
+        }
+    }
+
+    #[test]
+    fn the_keys_go_into_a_json_fields_tree_and_back() {
+        for look in crate::theme::Look::ALL {
+            let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro","seats":[3,4]}"#);
+            // Right (`l`) on the field: the root's line has the keys.
+            json_key(&mut harness, JsonKey::Right);
+            assert!(in_tree(&harness, tab, id), "{}", look.name);
+            assert!(line_ringed(&harness, "{"), "{}", look.name);
+            // Esc: the field, and again the grid.
+            json_key(&mut harness, JsonKey::Back);
+            assert!(!in_tree(&harness, tab, id), "{}", look.name);
+            assert!(field_focused(&harness, tab, id, 2), "{}", look.name);
+            assert!(!line_ringed(&harness, "{"), "{}", look.name);
+            json_key(&mut harness, JsonKey::Back);
+            assert!(!field_focused(&harness, tab, id, 2), "{}", look.name);
+            // Left on the open root folds it, and on the folded root goes
+            // back to the field.
+            focus_field(&mut harness, tab, id, 2);
+            json_key(&mut harness, JsonKey::Right);
+            json_key(&mut harness, JsonKey::Left);
+            assert!(harness.has("{ 2 keys }"), "{}", look.name);
+            assert!(in_tree(&harness, tab, id), "{}", look.name);
+            json_key(&mut harness, JsonKey::Left);
+            assert!(!in_tree(&harness, tab, id), "{}", look.name);
+            assert!(field_focused(&harness, tab, id, 2), "{}", look.name);
+        }
+    }
+
+    #[test]
+    fn a_field_whose_value_is_no_json_tree_takes_no_way_into_one() {
+        for look in crate::theme::Look::ALL {
+            let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro"}"#);
+            focus_field(&mut harness, tab, id, 1);
+            json_key(&mut harness, JsonKey::Right);
+            assert!(field_focused(&harness, tab, id, 1), "{}", look.name);
+            assert!(!in_tree(&harness, tab, id), "{}", look.name);
+        }
+    }
+
+    #[test]
+    fn the_keys_move_by_line_through_a_json_tree_and_fold_it() {
+        for look in crate::theme::Look::ALL {
+            let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro","seats":[3,4]}"#);
+            json_key(&mut harness, JsonKey::Right);
+            assert!(in_tree(&harness, tab, id), "{}", look.name);
+            // Every line, the closing ones too, and no further.
+            let lines = [
+                "{",
+                r#""plan": "pro","#,
+                r#""seats": ["#,
+                "3,",
+                "4",
+                "]",
+                "}",
+            ];
+            for line in &lines[1..] {
+                json_key(&mut harness, JsonKey::Down);
+                assert!(line_ringed(&harness, line), "{line} {}", look.name);
+            }
+            json_key(&mut harness, JsonKey::Down);
+            assert!(line_ringed(&harness, "}"), "{}", look.name);
+            json_key(&mut harness, JsonKey::Up);
+            assert!(line_ringed(&harness, "]"), "{}", look.name);
+            json_key(&mut harness, JsonKey::First);
+            assert!(line_ringed(&harness, "{"), "{}", look.name);
+            json_key(&mut harness, JsonKey::Last);
+            assert!(line_ringed(&harness, "}"), "{}", look.name);
+            // Right on an open array's first line: its first item. Left
+            // on that: up to the array, and there it folds.
+            json_key(&mut harness, JsonKey::First);
+            json_key(&mut harness, JsonKey::Down);
+            json_key(&mut harness, JsonKey::Down);
+            json_key(&mut harness, JsonKey::Right);
+            assert!(line_ringed(&harness, "3,"), "{}", look.name);
+            json_key(&mut harness, JsonKey::Left);
+            assert!(line_ringed(&harness, r#""seats": ["#), "{}", look.name);
+            json_key(&mut harness, JsonKey::Left);
+            assert!(harness.has(r#""seats": [ 2 items ]"#), "{}", look.name);
+            assert!(
+                line_ringed(&harness, r#""seats": [ 2 items ]"#),
+                "{}",
+                look.name
+            );
+            // Right unfolds it, and the keys stay on it.
+            json_key(&mut harness, JsonKey::Right);
+            assert!(harness.has("3,"), "{}", look.name);
+            assert!(line_ringed(&harness, r#""seats": ["#), "{}", look.name);
+            // The terminal look's `za` folds the line's node, or a value's
+            // parent.
+            if look.terminal {
+                json_key(&mut harness, JsonKey::Down);
+                type_key(&mut harness, Key::Z, "z");
+                type_key(&mut harness, Key::A, "a");
+                assert!(harness.has(r#""seats": [ 2 items ]"#), "{}", look.name);
+                type_key(&mut harness, Key::Z, "z");
+                type_key(&mut harness, Key::A, "a");
+                assert!(harness.has("3,"), "{}", look.name);
+            }
+        }
+    }
+
+    #[test]
+    fn a_json_trees_keys_copy_a_lines_value_or_its_path() {
+        for look in crate::theme::Look::ALL {
+            let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro","seats":[3,4]}"#);
+            let say = |text: &str| look.label(text);
+            let said = |harness: &Harness| crate::ui::toast::said(&harness.ctx);
+            json_key(&mut harness, JsonKey::Right);
+            json_key(&mut harness, JsonKey::Down);
+            json_key(&mut harness, JsonKey::Value);
+            assert_eq!(harness.copied.as_deref(), Some("pro"), "{}", look.name);
+            assert_eq!(
+                said(&harness),
+                Some(say("Copied meta.plan")),
+                "{}",
+                look.name
+            );
+            json_key(&mut harness, JsonKey::Path);
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some("meta->>'$.plan'"),
+                "{}",
+                look.name
+            );
+            assert_eq!(
+                said(&harness),
+                Some(say("Copied the path to meta.plan")),
+                "{}",
+                look.name
+            );
+            // The keys stayed in the tree, on that line.
+            assert!(in_tree(&harness, tab, id), "{}", look.name);
+            // An array from its closing line: its value and its path.
+            json_key(&mut harness, JsonKey::Last);
+            json_key(&mut harness, JsonKey::Up);
+            json_key(&mut harness, JsonKey::Value);
+            assert_eq!(harness.copied.as_deref(), Some("[3,4]"), "{}", look.name);
+            json_key(&mut harness, JsonKey::Path);
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some("meta->'$.seats'"),
+                "{}",
+                look.name
+            );
+            // The whole document has no path: nothing is copied.
+            json_key(&mut harness, JsonKey::First);
+            json_key(&mut harness, JsonKey::Path);
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some("meta->'$.seats'"),
+                "{}",
+                look.name
+            );
+            assert_eq!(
+                said(&harness),
+                Some(say("The whole document has no path")),
+                "{}",
+                look.name
+            );
+            // No row was yanked by the terminal look's `yy`.
+            let object = harness.app.workspace(tab).unwrap().object_tab(id).unwrap();
+            assert!(object.yanked.is_none(), "{}", look.name);
+        }
+    }
+
+    #[test]
+    fn shift_f10_opens_a_json_lines_menu_whose_items_name_their_keys() {
+        for look in desktop_looks() {
+            let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro","seats":[3,4]}"#);
+            json_key(&mut harness, JsonKey::Right);
+            json_key(&mut harness, JsonKey::Down);
+            harness.press(Key::F10, Modifiers::SHIFT);
+            assert!(egui::Popup::is_any_open(&harness.ctx), "{}", look.name);
+            assert!(line_tinted(&harness, r#""plan": "pro","#), "{}", look.name);
+            assert_eq!(
+                focused_name(&harness.settle()),
+                "Copy value",
+                "{}",
+                look.name
+            );
+            let key = |command| {
+                crate::ui::keys::written_in(
+                    &harness.ctx,
+                    &look,
+                    command,
+                    crate::keymap::Scope::Inspector,
+                )
+            };
+            let (value, path) = (
+                key(crate::keymap::Command::CopyJsonValue),
+                key(crate::keymap::Command::CopyJsonPath),
+            );
+            assert!(
+                harness.painted_rect(value.as_str()).is_some(),
+                "{}",
+                look.name
+            );
+            assert!(
+                harness.painted_rect(path.as_str()).is_some(),
+                "{}",
+                look.name
+            );
+            // Down and Enter: the path, and the keys are back on the line.
+            harness.press(Key::ArrowDown, Modifiers::NONE);
+            harness.press(Key::Enter, Modifiers::NONE);
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some("meta->>'$.plan'"),
+                "{}",
+                look.name
+            );
+            assert!(!egui::Popup::is_any_open(&harness.ctx), "{}", look.name);
+            assert!(in_tree(&harness, tab, id), "{}", look.name);
+            // Esc closes it and leaves the keys on the line too.
+            harness.press(Key::F10, Modifiers::SHIFT);
+            assert!(egui::Popup::is_any_open(&harness.ctx), "{}", look.name);
+            harness.press(Key::Escape, Modifiers::NONE);
+            assert!(!egui::Popup::is_any_open(&harness.ctx), "{}", look.name);
+            assert!(in_tree(&harness, tab, id), "{}", look.name);
+            assert!(line_ringed(&harness, r#""plan": "pro","#), "{}", look.name);
+        }
+    }
+
+    #[test]
+    fn the_terminal_looks_json_picker_names_the_yanks() {
+        let look = crate::theme::Look::omarchy();
+        let (mut harness, _, _) = json_field(look, r#"{"plan":"pro"}"#);
+        right_click_line(&mut harness, r#""plan": "pro""#);
+        assert!(harness.painted_rect("yy").is_some());
+        assert!(harness.painted_rect("yp").is_some());
+    }
+
+    #[test]
+    fn the_keys_leave_a_json_tree_when_another_row_shows() {
+        for look in crate::theme::Look::ALL {
+            let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro"}"#);
+            json_key(&mut harness, JsonKey::Right);
+            json_key(&mut harness, JsonKey::Down);
+            select(&mut harness, tab, id, (1, 2));
+            assert!(harness.has(r#""plan": "max""#), "{}", look.name);
+            assert!(!in_tree(&harness, tab, id), "{}", look.name);
+            assert!(field_focused(&harness, tab, id, 2), "{}", look.name);
+            // Back on the first row, the keys come back to its root.
+            select(&mut harness, tab, id, (0, 2));
+            json_key(&mut harness, JsonKey::Right);
+            assert!(line_ringed(&harness, r#""plan": "pro""#), "{}", look.name);
+        }
+    }
+
+    #[test]
+    fn text_selected_in_a_json_line_copies_as_that_text() {
+        for look in desktop_looks() {
+            let (mut harness, _, _) = json_field(look, r#"{"plan":"pro"}"#);
+            let tree = harness.settle();
+            let line =
+                crate::testing::bounds(&tree, r#""plan": "pro""#, egui::accesskit::Role::TreeItem)
+                    .expect("the line");
+            let (from, to) = (
+                line.left_center() + egui::vec2(1.0, 0.0),
+                line.right_center() - egui::vec2(1.0, 0.0),
+            );
+            let button = |pos, pressed| egui::Event::PointerButton {
+                pos,
+                button: egui::PointerButton::Primary,
+                pressed,
+                modifiers: Modifiers::NONE,
+            };
+            harness.frame(vec![egui::Event::PointerMoved(from)]);
+            harness.frame(vec![button(from, true)]);
+            harness.frame(vec![egui::Event::PointerMoved(to)]);
+            harness.frame(vec![button(to, false)]);
+            harness.copy(false);
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some(r#""plan": "pro""#),
+                "{}",
+                look.name
+            );
+        }
+    }
+
+    #[test]
+    fn a_screen_reader_hears_the_json_line_the_keys_are_on() {
+        let (mut harness, _, _) =
+            json_field(crate::theme::Look::macos(), r#"{"plan":"pro","seats":[3]}"#);
+        json_key(&mut harness, JsonKey::Right);
+        json_key(&mut harness, JsonKey::Down);
+        let tree = harness.settle();
+        let (_, node) = tree
+            .nodes
+            .iter()
+            .find(|(_, node)| {
+                node.role() == egui::accesskit::Role::Tree && node.label() == Some("meta")
+            })
+            .expect("the tree");
+        let line = node.active_descendant().expect("the cursor's line");
+        let (_, line) = tree.nodes.iter().find(|(id, _)| *id == line).unwrap();
+        assert_eq!(line.role(), egui::accesskit::Role::TreeItem);
+        assert_eq!(line.value(), Some(r#""plan": "pro","#));
+        assert_eq!(line.description(), Some("meta.plan"));
+        assert_eq!(line.level(), Some(2));
+        // A closing line says it ends its node.
+        json_key(&mut harness, JsonKey::Last);
+        json_key(&mut harness, JsonKey::Up);
+        let tree = harness.settle();
+        let (_, end) = tree
+            .nodes
+            .iter()
+            .find(|(_, node)| node.value() == Some("]"))
+            .unwrap();
+        assert_eq!(end.description(), Some("meta.seats, end"));
+        let (_, seats) = tree
+            .nodes
+            .iter()
+            .find(|(_, node)| node.value() == Some(r#""seats": ["#))
+            .unwrap();
+        assert_eq!(seats.is_expanded(), Some(true));
+    }
+
+    #[test]
+    fn the_terminal_looks_json_field_and_tree_name_their_keys() {
+        let look = crate::theme::Look::omarchy();
+        let (mut harness, tab, id) = json_field(look, r#"{"plan":"pro"}"#);
+        harness.settle();
+        assert!(harness.painted_rect("l tree · za fold").is_some());
+        json_key(&mut harness, JsonKey::Right);
+        assert!(in_tree(&harness, tab, id));
+        let tree = harness.settle();
+        let labels = crate::testing::labels(&tree);
+        for hint in ["j/k line", "h/l fold", "yy value", "yp path", "esc field"] {
+            assert!(
+                harness.painted_rect(hint).is_some() || labels.iter().any(|label| label == hint),
+                "{hint}"
+            );
+        }
     }
 
     #[test]
````

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib -- json`

Expected: they don't compile yet, for want of the tree's keys:

```text
error[E0425]: cannot find function `has_keys` in module `crate::ui::json_view`
error: could not compile `tabletist` (lib test) due to 1 previous error
```

- [ ] **Step 3: Give the tree its stop, its cursor and its answers**

**The tree** (`json_view.rs`):
- `Field` gains `stop`.
- New: `tree_stop`, `Ask`, `ask`, `enter`, `drawn` and `has_keys`.
- `show` answers the asks over last frame's lines before it draws.
- `row` records each line, rings the cursor's, and gives the line its tree item.
- The copy moves out of `View` so the keys can copy too.
- The menu names its keys, and its first item takes the keys when a key opened it.

````diff
diff --git a/src/ui/json_view.rs b/src/ui/json_view.rs
--- a/src/ui/json_view.rs
+++ b/src/ui/json_view.rs
@@ -3,7 +3,7 @@
 use std::sync::Arc;
 
 use egui::cache::{ComputerMut, FrameCache};
-use egui::{Align, Color32, Id, Label, Layout, Sense, Ui, WidgetInfo, vec2};
+use egui::{Align, Color32, CornerRadius, Id, Label, Layout, Sense, Ui, WidgetInfo, vec2};
 use serde::de::{MapAccess, SeqAccess, Visitor};
 use tabletist_db::{Value, ValueKind};
 
@@ -313,6 +313,103 @@
     /// PostgreSQL.
     pub kind: ValueKind,
     pub engine: crate::json_part::Engine,
+    /// The field's keyboard stop, where the field takes the keys: its tree
+    /// takes them from there ([`enter`]). None where it takes none.
+    pub stop: Option<Id>,
+}
+
+/// The keyboard stop of the tree of the field whose stop is `field`: one
+/// per field, as the field's is.
+pub fn tree_stop(field: Id) -> Id {
+    field.with("json-tree")
+}
+
+/// What a key asked of a tree, which it does as it is drawn next.
+#[derive(Clone, Copy, Debug, PartialEq, Eq)]
+pub enum Ask {
+    Up,
+    Down,
+    First,
+    Last,
+    /// Unfold, or go to the first child.
+    Right,
+    /// Fold, or go up to the parent; from the folded root, the field.
+    Left,
+    /// Fold or unfold the line's node.
+    Fold,
+    CopyValue,
+    CopyPath,
+    Menu,
+    /// Back to the field.
+    Leave,
+}
+
+fn asks_id(stop: Id) -> Id {
+    stop.with("asks")
+}
+
+/// Leaves `ask` for the tree of the field `field`, to answer as it is
+/// drawn: the keys are read before the panel is.
+pub fn ask(ctx: &egui::Context, field: Id, ask: Ask) {
+    let id = asks_id(tree_stop(field));
+    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Ask>>(id).push(ask));
+}
+
+/// Gives the keys to the tree of the field `field`, if its value was
+/// drawn as one last frame. Returns whether it was.
+pub fn enter(ctx: &egui::Context, field: Id) -> bool {
+    if !drawn(ctx, field) {
+        return false;
+    }
+    let stop = tree_stop(field);
+    ctx.data_mut(|data| {
+        data.remove::<Id>(stop.with("doc"));
+        data.remove::<Vec<Ask>>(asks_id(stop));
+    });
+    ctx.memory_mut(|memory| memory.request_focus(stop));
+    true
+}
+
+/// Whether the value of the field `field` was drawn as a tree last frame,
+/// where the field takes the keys.
+pub fn drawn(ctx: &egui::Context, field: Id) -> bool {
+    let at: Option<u64> = ctx.data(|data| data.get_temp(tree_stop(field).with("drawn")));
+    at.is_some_and(|pass| pass + 1 >= ctx.cumulative_pass_nr())
+}
+
+/// Whether the tree of the field `field` has the keys.
+pub fn has_keys(ctx: &egui::Context, field: Id) -> bool {
+    ctx.memory(|memory| memory.has_focus(tree_stop(field)))
+}
+
+/// Where the keys are in a tree: a node, by its place, on its first line
+/// or its closing one.
+#[derive(Clone, Debug, Default, PartialEq, Eq)]
+struct Spot {
+    place: Vec<usize>,
+    closing: bool,
+}
+
+/// A line as it was drawn, for the keys to move over.
+#[derive(Clone)]
+struct Seen {
+    spot: Spot,
+    /// An object's or array's: its fold's id, and whether it is open.
+    fold: Option<(Id, bool)>,
+    /// Its node's name, a path from the column (`meta.tags[0]`).
+    name: String,
+    /// Its menu's pop-up.
+    menu: Id,
+}
+
+/// What answering an ask came to.
+enum Answer {
+    /// Go on with the next ask.
+    Next,
+    /// A fold changed the lines: the asks left wait for them to be drawn.
+    Redraw,
+    /// The keys went back to the field.
+    Left,
 }
 
 /// Draws `doc`, the value of `field`. `id` identifies the value.
@@ -332,6 +429,54 @@
     // the first line of an object as well as its closing one.
     let menu = id.with("menu");
     let menu_was: Option<Id> = ui.data(|data| data.get_temp(menu));
+    let stop = field.stop.map(tree_stop);
+    let cursor_id = id.with("cursor");
+    let mut cursor: Spot = ui.data(|data| data.get_temp(cursor_id)).unwrap_or_default();
+    let before = cursor.clone();
+    let mut has_keys = stop.is_some_and(|stop| ui.memory(|memory| memory.has_focus(stop)));
+    if let (Some(stop), Some(field_stop), true) = (stop, field.stop, has_keys) {
+        // The keys are this document's: another under the stop (the next
+        // row's, or this one saved or reloaded) gives them to the field.
+        let had: Option<Id> = ui.data(|data| data.get_temp(stop.with("doc")));
+        if had.is_some_and(|had| had != id) {
+            give_back(ui.ctx(), stop, field_stop);
+            has_keys = false;
+        } else {
+            ui.data_mut(|data| data.insert_temp(stop.with("doc"), id));
+            let lines: Option<Arc<Vec<Seen>>> = ui.data(|data| data.get_temp(id.with("lines")));
+            let asks: Vec<Ask> =
+                ui.data_mut(|data| data.remove_temp(asks_id(stop)).unwrap_or_default());
+            if let Some(lines) = lines.filter(|lines| !lines.is_empty()) {
+                let part = Part {
+                    source: &doc.source,
+                    field,
+                    locale,
+                    look,
+                };
+                let mut asks = asks.into_iter();
+                for ask in asks.by_ref() {
+                    match answer(ui.ctx(), &lines, &mut cursor, ask, &part) {
+                        Answer::Next => {}
+                        Answer::Redraw => break,
+                        Answer::Left => {
+                            give_back(ui.ctx(), stop, field_stop);
+                            has_keys = false;
+                            break;
+                        }
+                    }
+                }
+                // What a fold left waits for its lines: the next frame.
+                let left: Vec<Ask> = asks.collect();
+                if has_keys && !left.is_empty() {
+                    ui.data_mut(|data| data.insert_temp(asks_id(stop), left));
+                    ui.ctx().request_repaint();
+                }
+            }
+        }
+    }
+    if cursor != before {
+        ui.data_mut(|data| data.insert_temp(cursor_id, cursor.clone()));
+    }
     let mut view = View {
         locale,
         palette,
@@ -347,8 +492,14 @@
         place: Vec::new(),
         menu_was,
         menu_now: None,
-    };
-    ui.scope(|ui| {
+        stop: stop.filter(|_| has_keys),
+        cursor,
+        moved: false,
+        seen: Vec::new(),
+        cursor_line: None,
+    };
+    view.moved = view.cursor != before;
+    let drawn = ui.scope(|ui| {
         // The role carries the design's line height.
         ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
         let slot = Slot {
@@ -358,6 +509,12 @@
         };
         view.node(ui, 0, slot, &doc.root, id.with(folding.generation));
     });
+    // A tree its field can give the keys to keeps its lines for them.
+    if let Some(stop) = stop {
+        tree_keys(ui, stop, drawn.response.rect, &view, field.name);
+        let seen = std::mem::take(&mut view.seen);
+        ui.data_mut(|data| data.insert_temp(id.with("lines"), Arc::new(seen)));
+    }
     if view.menu_now != menu_was {
         ui.data_mut(|data| match view.menu_now {
             Some(node) => {
@@ -478,6 +635,185 @@
     /// The node whose menu was open last frame, and the one open now.
     menu_was: Option<Id>,
     menu_now: Option<Id>,
+    /// The tree's keyboard stop, while it has the keys.
+    stop: Option<Id>,
+    /// Where the keys are, and whether a key moved them this frame.
+    cursor: Spot,
+    moved: bool,
+    /// The lines drawn, in order.
+    seen: Vec<Seen>,
+    /// The cursor's line's label, for a screen reader.
+    cursor_line: Option<Id>,
+}
+
+/// What a copy reads: the document's text, its field, and how to say it.
+struct Part<'a> {
+    source: &'a str,
+    field: Field<'a>,
+    locale: Locale,
+    look: &'a theme::Look,
+}
+
+/// Gives the keys back from the tree `stop` to its field.
+fn give_back(ctx: &egui::Context, stop: Id, field: Id) {
+    ctx.data_mut(|data| {
+        data.remove::<Id>(stop.with("doc"));
+        data.remove::<Vec<Ask>>(asks_id(stop));
+    });
+    ctx.memory_mut(|memory| memory.request_focus(field));
+}
+
+/// Answers one ask of the keys, over the `lines` last drawn.
+fn answer(
+    ctx: &egui::Context,
+    lines: &[Seen],
+    cursor: &mut Spot,
+    ask: Ask,
+    part: &Part<'_>,
+) -> Answer {
+    // The cursor's line, or the line of the folded node it is under.
+    let at = lines
+        .iter()
+        .position(|line| line.spot == *cursor)
+        .or_else(|| {
+            (0..cursor.place.len()).rev().find_map(|depth| {
+                let spot = Spot {
+                    place: cursor.place[..depth].to_vec(),
+                    closing: false,
+                };
+                lines.iter().position(|line| line.spot == spot)
+            })
+        })
+        .unwrap_or(0);
+    let line = &lines[at];
+    let last = lines.len() - 1;
+    let go = |cursor: &mut Spot, to: usize| *cursor = lines[to].spot.clone();
+    // The node's parent's first line, where there is one.
+    let parent = |spot: &Spot| {
+        let (_, up) = spot.place.split_last()?;
+        let spot = Spot {
+            place: up.to_vec(),
+            closing: false,
+        };
+        lines.iter().find(|line| line.spot == spot)
+    };
+    let fold = |fold: Id, open: bool| ctx.data_mut(|data| data.insert_temp(fold, open));
+    match ask {
+        Ask::Up => go(cursor, at.saturating_sub(1)),
+        Ask::Down => go(cursor, (at + 1).min(last)),
+        Ask::First => go(cursor, 0),
+        Ask::Last => go(cursor, last),
+        Ask::Right => match line.fold {
+            Some((id, false)) => {
+                fold(id, true);
+                *cursor = line.spot.clone();
+                return Answer::Redraw;
+            }
+            Some((_, true)) if !line.spot.closing && at < last => go(cursor, at + 1),
+            _ => *cursor = line.spot.clone(),
+        },
+        Ask::Left => match (line.fold, parent(&line.spot)) {
+            (Some((id, true)), _) => {
+                fold(id, false);
+                *cursor = Spot {
+                    place: line.spot.place.clone(),
+                    closing: false,
+                };
+                return Answer::Redraw;
+            }
+            (_, Some(up)) => *cursor = up.spot.clone(),
+            (_, None) => return Answer::Left,
+        },
+        Ask::Fold => {
+            // A value's fold is its parent's.
+            let node = if line.fold.is_some() {
+                Some(line)
+            } else {
+                parent(&line.spot)
+            };
+            if let Some((node, (id, open))) = node.and_then(|node| Some((node, node.fold?))) {
+                fold(id, !open);
+                *cursor = Spot {
+                    place: node.spot.place.clone(),
+                    closing: false,
+                };
+                return Answer::Redraw;
+            }
+        }
+        Ask::CopyValue => copy(ctx, part, &line.spot.place, Pick::Value, &line.name),
+        Ask::CopyPath => copy(ctx, part, &line.spot.place, Pick::Path, &line.name),
+        Ask::Menu => {
+            *cursor = line.spot.clone();
+            egui::Popup::open_id(ctx, line.menu);
+            ctx.data_mut(|data| data.insert_temp(line.menu.with("by key"), true));
+        }
+        Ask::Leave => return Answer::Left,
+    }
+    Answer::Next
+}
+
+/// Copies the value of the node at `place`, or its path, and says so,
+/// naming the node by `name`. The whole document has no path.
+fn copy(ctx: &egui::Context, part: &Part<'_>, place: &[usize], pick: Pick, name: &str) {
+    let Field {
+        column,
+        kind,
+        engine,
+        ..
+    } = part.field;
+    let (text, said) = match pick {
+        Pick::Value => (
+            crate::json_part::value(part.source, place),
+            gettext(part.locale, "Copied {path}"),
+        ),
+        Pick::Path => (
+            crate::json_part::path(part.source, place, engine, column, kind),
+            gettext(part.locale, "Copied the path to {path}"),
+        ),
+    };
+    match text {
+        Some(text) => {
+            ctx.copy_text(text);
+            let said = crate::i18n::fill(&part.look.label(&said), &[("{path}", name)]);
+            crate::ui::toast::say(ctx, &said);
+        }
+        None if place.is_empty() => {
+            let said = gettext(part.locale, "The whole document has no path");
+            crate::ui::toast::say(ctx, &part.look.label(&said));
+        }
+        None => {}
+    }
+}
+
+/// The tree's keyboard stop, over the lines it drew in `rect`: it takes
+/// the keys only from its field ([`enter`]), never by Tab, so it is a
+/// stop only while it has them. A screen reader hears it as a tree, named
+/// by its column, at the cursor's line.
+fn tree_keys(ui: &mut Ui, stop: Id, rect: egui::Rect, view: &View<'_>, name: &str) {
+    let ctx = ui.ctx().clone();
+    let pass = ctx.cumulative_pass_nr();
+    ctx.data_mut(|data| data.insert_temp(stop.with("drawn"), pass));
+    if view.stop.is_none() {
+        return;
+    }
+    let response = ui.interact(rect, stop, Sense::focusable_noninteractive());
+    // The tree's keys are read in `ui/keys.rs`: egui neither moves the
+    // keyboard off it with the arrows nor drops it with Esc.
+    let keys = egui::EventFilter {
+        vertical_arrows: true,
+        horizontal_arrows: true,
+        escape: true,
+        ..Default::default()
+    };
+    ctx.memory_mut(|memory| memory.set_focus_lock_filter(stop, keys));
+    let line = view.cursor_line;
+    ctx.accesskit_node_builder(response.id, |node| {
+        node.set_role(egui::accesskit::Role::Tree);
+        node.set_label(name);
+        if let Some(line) = line {
+            node.set_active_descendant(line.accesskit_id());
+        }
+    });
 }
 
 /// What a line's menu copies.
@@ -488,11 +824,14 @@
 }
 
 /// The node a line is of, for its menu: its id, and its name, a path from
-/// the column (`meta.tags[0]`).
+/// the column (`meta.tags[0]`). An object's or array's lines have its
+/// fold (its id, and whether it is open), and its last is its closing one.
 #[derive(Clone, Copy)]
 struct Target<'s> {
     id: Id,
     name: &'s str,
+    fold: Option<(Id, bool)>,
+    closing: bool,
 }
 
 /// The colour a member's name is written in: the tree's, and the editor's
@@ -511,7 +850,12 @@
             return;
         }
         let Slot { key, name, comma } = slot;
-        let target = Target { id, name };
+        let target = Target {
+            id,
+            name,
+            fold: None,
+            closing: false,
+        };
         let mut job = self.line();
         if let Some(key) = key {
             self.push(&mut job, key, self.keys);
@@ -555,6 +899,10 @@
         let open = ui
             .data(|data| data.get_temp(id))
             .unwrap_or(self.all.unwrap_or(depth == 0 || self.open_all));
+        let target = Target {
+            fold: Some((id, open)),
+            ..target
+        };
         self.push(&mut job, open_bracket, self.palette.text);
         if !open {
             self.folded += 1;
@@ -611,6 +959,10 @@
                 self.push(&mut job, ",", self.palette.text);
             }
             // The closing line is its object's, and opens its menu.
+            let target = Target {
+                closing: true,
+                ..target
+            };
             self.row(ui, depth, None, job, target);
         }
     }
@@ -667,23 +1019,23 @@
                 text.job_mut().wrap.break_anywhere = true;
                 let laid = text.layout(ui.ctx());
                 let label = ui.add(Label::new(laid.galley).selectable(true));
+                let line =
+                    egui::Rect::from_x_y_ranges(edge..=ui.max_rect().right(), label.rect.y_range());
                 // The menu is the node's: the label's id is its place, and
                 // the next row's document draws its lines in the same places.
-                let menu = crate::ui::menu::context_id(
-                    &label,
-                    label.id.with(target.id),
-                    self.look,
-                    self.palette,
-                    |ui| self.menu(ui),
-                );
+                let popup = label.id.with(target.id);
+                // Opened by a key, under the line's text, not at the pointer.
+                let by_key = popup.with("by key");
+                let keyed = ui.data(|data| data.get_temp::<bool>(by_key)).is_some();
+                let at = keyed.then(|| label.rect.left_bottom());
+                let menu =
+                    crate::ui::menu::context_at(&label, popup, at, self.look, self.palette, |ui| {
+                        self.menu(ui, popup)
+                    });
                 if menu.is_some() {
                     self.menu_now = Some(target.id);
                 }
                 if menu.is_some() || self.menu_was == Some(target.id) {
-                    let line = egui::Rect::from_x_y_ranges(
-                        edge..=ui.max_rect().right(),
-                        label.rect.y_range(),
-                    );
                     let tint = if self.look.terminal {
                         self.palette.selection
                     } else {
@@ -691,6 +1043,60 @@
                     };
                     ui.painter()
                         .set(behind, egui::Shape::rect_filled(line, 0.0, tint));
+                }
+                // A menu a key opened gives the keys back to the tree as
+                // it closes.
+                if menu.is_none() && keyed {
+                    ui.data_mut(|data| data.remove::<bool>(by_key));
+                    if let Some(stop) = self.stop.or(self.field.stop.map(tree_stop)) {
+                        ui.memory_mut(|memory| memory.request_focus(stop));
+                    }
+                }
+                let spot = Spot {
+                    place: self.place.clone(),
+                    closing: target.closing,
+                };
+                // The line the keys are on takes the ring a focused row
+                // takes, as the sidebar's tree draws its cursor.
+                if self.stop.is_some() && spot == self.cursor {
+                    ui.painter().rect_stroke(
+                        line,
+                        CornerRadius::same(self.look.radius.saturating_sub(2)),
+                        egui::Stroke::new(2.0, self.palette.accent),
+                        egui::StrokeKind::Inside,
+                    );
+                    if self.moved {
+                        ui.scroll_to_rect(line, None);
+                    }
+                    self.cursor_line = Some(label.id);
+                }
+                // A screen reader hears the line as an item of the tree:
+                // its text, then its node's path.
+                let closing = target.closing;
+                let said = if closing {
+                    crate::i18n::fill(
+                        &gettext(self.locale, "{path}, end"),
+                        &[("{path}", target.name)],
+                    )
+                } else {
+                    target.name.to_owned()
+                };
+                let expanded = target.fold.filter(|_| !closing).map(|(_, open)| open);
+                ui.ctx().accesskit_node_builder(label.id, |node| {
+                    node.set_role(egui::accesskit::Role::TreeItem);
+                    node.set_level(depth + 1);
+                    if let Some(open) = expanded {
+                        node.set_expanded(open);
+                    }
+                    node.set_description(said);
+                });
+                if self.field.stop.is_some() {
+                    self.seen.push(Seen {
+                        spot,
+                        fold: target.fold,
+                        name: target.name.to_owned(),
+                        menu: popup,
+                    });
                 }
                 let clicked = match toggle {
                     Some((open, text, id)) => {
@@ -707,23 +1113,49 @@
             })
             .inner;
         if let Some(pick) = picked {
-            self.copy(ui.ctx(), pick, target.name);
+            let part = Part {
+                source: self.source,
+                field: self.field,
+                locale: self.locale,
+                look: self.look,
+            };
+            copy(ui.ctx(), &part, &self.place, pick, target.name);
         }
         clicked
     }
 
-    /// A line's menu: Copy value, and Copy path but on the root, whose
-    /// path is its column. Returns what was picked.
-    fn menu(&self, ui: &mut Ui) -> Option<Pick> {
+    /// A line's menu, `popup`: Copy value, and Copy path but on the root,
+    /// whose path is its column. Each names its key in the tree. Opened by
+    /// a key, its first row takes the keys. Returns what was picked.
+    fn menu(&self, ui: &mut Ui, popup: Id) -> Option<Pick> {
+        use crate::keymap::{Command, Scope};
         let mut picked = None;
+        let key =
+            |command| crate::ui::keys::written_in(ui.ctx(), self.look, command, Scope::Inspector);
+        let (value_key, path_key) = (key(Command::CopyJsonValue), key(Command::CopyJsonPath));
         let value = self.look.label(&gettext(self.locale, "Copy value"));
-        let item = crate::ui::menu::Item::action(&value);
-        if item.show(ui, self.look, self.palette).clicked() {
+        let item = crate::ui::menu::Item::action(&value)
+            .hint("", &value_key)
+            .hint_shown(true);
+        let first = item.show(ui, self.look, self.palette);
+        let given = popup.with("given");
+        let by_key = ui
+            .data(|data| data.get_temp::<bool>(popup.with("by key")))
+            .is_some();
+        if by_key && ui.data(|data| data.get_temp::<bool>(given)).is_none() {
+            first.request_focus();
+            ui.data_mut(|data| data.insert_temp(given, true));
+        } else if !by_key {
+            ui.data_mut(|data| data.remove::<bool>(given));
+        }
+        if first.clicked() {
             picked = Some(Pick::Value);
         }
         if !self.place.is_empty() {
             let path = self.look.label(&gettext(self.locale, "Copy path"));
-            let item = crate::ui::menu::Item::action(&path);
+            let item = crate::ui::menu::Item::action(&path)
+                .hint("", &path_key)
+                .hint_shown(true);
             if item.show(ui, self.look, self.palette).clicked() {
                 picked = Some(Pick::Path);
             }
@@ -734,32 +1166,6 @@
             ui.close();
         }
         picked
-    }
-
-    /// Copies the value of the node drawn now, or its path, and says so,
-    /// naming the node by `name`.
-    fn copy(&self, ctx: &egui::Context, pick: Pick, name: &str) {
-        let Field {
-            column,
-            kind,
-            engine,
-            ..
-        } = self.field;
-        let (text, said) = match pick {
-            Pick::Value => (
-                crate::json_part::value(self.source, &self.place),
-                gettext(self.locale, "Copied {path}"),
-            ),
-            Pick::Path => (
-                crate::json_part::path(self.source, &self.place, engine, column, kind),
-                gettext(self.locale, "Copied the path to {path}"),
-            ),
-        };
-        if let Some(text) = text {
-            ctx.copy_text(text);
-            let said = crate::i18n::fill(&self.look.label(&said), &[("{path}", name)]);
-            crate::ui::toast::say(ctx, &said);
-        }
     }
 
     /// The fold toggle of the node `id`. The id is the node's, not the
````

**The panel** (`row_panel.rs`) passes the field's stop (none on a row the form has no part in). `focused_field` counts the tree as its field's. Omarchy's hint names the way in.

````diff
diff --git a/src/ui/row_panel.rs b/src/ui/row_panel.rs
--- a/src/ui/row_panel.rs
+++ b/src/ui/row_panel.rs
@@ -52,7 +52,11 @@
     columns: usize,
 ) -> Option<usize> {
     let focused = ctx.memory(|memory| memory.focused())?;
-    (0..columns).find(|col| field_stop(tab, id, *col) == focused)
+    // A field's JSON tree is the field's too.
+    (0..columns).find(|col| {
+        let stop = field_stop(tab, id, *col);
+        stop == focused || json_view::tree_stop(stop) == focused
+    })
 }
 /// The most it can be dragged to.
 const WIDEST: f32 = 560.0;
@@ -1217,7 +1221,6 @@
                 locale,
                 fold,
                 texts,
-                copy_key: source.table,
                 fresh: fresh.as_ref(),
                 engine: crate::json_part::Engine::of(
                     workspace.driver,
@@ -1486,8 +1489,6 @@
     fold: bool,
     /// The selected row's text, formatted by the app.
     texts: Option<&'a crate::model::RowFields>,
-    /// Whether `y` copies the selected cell: in a table, not in a result.
-    copy_key: bool,
     /// The form of the new row the panel shows. `None` for a row that is
     /// loaded: a page's, a result's.
     fresh: Option<&'a Fresh>,
@@ -1595,7 +1596,6 @@
         palette,
         locale,
         texts,
-        copy_key,
         fresh,
         ..
     } = skin;
@@ -1907,24 +1907,26 @@
         );
         let mut child = ui.new_child(egui::UiBuilder::new().max_rect(copy));
         if look.terminal {
-            // "za fold · v y copy", keys in the text colour, at the right. A
-            // SQL result has no `y`: the hint offers only the fold.
+            // "l tree · za fold", keys in the text colour, at the right. A
+            // field that takes no keys (a SQL result's) has no way into its
+            // tree: the hint offers only the fold.
             let role = TextRole::OCaption;
             let key = |command| crate::ui::keys::written(ui.ctx(), look, command);
-            let (fold, copy) = (key(Command::FoldDocuments), key(Command::CopyCells));
-            let hints = Text::new(look)
-                .add(role, &fold, palette.text)
-                .space(role, " ");
-            let hints = if copy_key {
-                hints
-                    .add(role, "fold ·", palette.dim)
+            let (fold, into) = (key(Command::FoldDocuments), key(Command::EnterJson));
+            let word = |text: &'static str| look.label(&gettext(locale, text));
+            let mut hints = Text::new(look);
+            if part != Part::Read {
+                hints = hints
+                    .add(role, &into, palette.text)
                     .space(role, " ")
-                    .add(role, &copy, palette.text)
-                    .space(role, " ")
-                    .add(role, "copy", palette.dim)
-            } else {
-                hints.add(role, "fold", palette.dim)
-            };
+                    .add(role, &format!("{} ·", word("tree")), palette.dim)
+                    .space(role, " ");
+            }
+            let hints = hints.add(role, &fold, palette.text).space(role, " ").add(
+                role,
+                &word("fold"),
+                palette.dim,
+            );
             let hints = widgets::paint_text_right(ui, line.right(), line.center().y, hints);
             if caption_button(&mut child, Icon::Copy, &copy_label, false, look, palette).clicked() {
                 ui.ctx().copy_text(format::plain_text(value));
@@ -2051,6 +2053,8 @@
                 // box of a plain value does: the design's pending
                 // document has the amber line round it.
                 edge: tone.map(|tone| tone.edge(look, palette)),
+                // A row the form has no part in takes no keys.
+                stop: (part != Part::Read).then_some(stop),
             };
             value_of(
                 ui, tab, tab_id, row, col, column, value, info, tag, skin, read, actions,
@@ -2675,6 +2679,9 @@
     /// The line round a document's frame, where its cell is pending or in
     /// trouble.
     edge: Option<egui::Color32>,
+    /// The field's keyboard stop, where the field takes the keys: a
+    /// document's tree takes them from it.
+    stop: Option<Id>,
 }
 
 /// What a field's value came to on screen.
@@ -2719,6 +2726,7 @@
         pad,
         color,
         edge,
+        stop,
     } = read;
     let request = texts.and_then(|texts| texts.request);
     let column_name = format::display_safe(&column.name);
@@ -2751,6 +2759,7 @@
             column: &column.name,
             kind: column.kind,
             engine: skin.engine,
+            stop,
         };
         if look.terminal {
             json_view::show(ui, id, &doc, field, locale, palette, look);
````

**The menu** (`menu.rs`) can stand where it is given, for a key:

````diff
diff --git a/src/ui/menu.rs b/src/ui/menu.rs
--- a/src/ui/menu.rs
+++ b/src/ui/menu.rs
@@ -499,8 +499,26 @@
     palette: &Palette,
     add: impl FnOnce(&mut Ui) -> R,
 ) -> Option<R> {
-    egui::Popup::context_menu(target)
-        .id(id)
+    context_at(target, id, None, look, palette, add)
+}
+
+/// [`context_id`], at `at` where it is given: a menu a key opened (with
+/// [`egui::Popup::open_id`]) stands by what it is for, as there is no
+/// pointer to stand at.
+pub fn context_at<R>(
+    target: &Response,
+    id: egui::Id,
+    at: Option<egui::Pos2>,
+    look: &Look,
+    palette: &Palette,
+    add: impl FnOnce(&mut Ui) -> R,
+) -> Option<R> {
+    let popup = egui::Popup::context_menu(target).id(id);
+    let popup = match at {
+        Some(at) => popup.at_position(at),
+        None => popup,
+    };
+    popup
         .frame(frame(look, palette))
         .show(|ui| rows(ui, 0.0, add))
         .map(|shown| shown.inner)
````

**The keys handler** (`keys.rs`):
- `json_keys` runs before the field's keys.
- The letters read the tree's keys while `When::JsonTree` holds.
- Ctrl+H from the tree drops its keys too.
- A copy chord leaves a label's selection to egui.

````diff
diff --git a/src/ui/keys.rs b/src/ui/keys.rs
--- a/src/ui/keys.rs
+++ b/src/ui/keys.rs
@@ -707,6 +707,10 @@
     // Normal mode: no text field has the keyboard. A chord the keymap
     // gives to normal mode is the field's own while one has it.
     let normal = !editing;
+    // The row panel's JSON tree has the keys, or its field does and goes
+    // into it: their keys are read before the field's and the grid's,
+    // which share some of them (the arrows, the copy, Esc).
+    let in_json = !editing && app.dialog.is_none() && json_keys(app, ctx, field, normal);
     // Something of the tab in front is loading or running: its cancel has
     // something to cancel.
     let busy = app.is_busy(active);
@@ -1370,7 +1374,11 @@
                 // cell of that column.
                 (0, Some(col), Some((tab, id)), _) => {
                     let stop = crate::ui::row_panel::field_stop(tab, id, col);
-                    ctx.memory_mut(|memory| memory.surrender_focus(stop));
+                    let tree = crate::ui::json_view::tree_stop(stop);
+                    ctx.memory_mut(|memory| {
+                        memory.surrender_focus(stop);
+                        memory.surrender_focus(tree);
+                    });
                     actions.push(Action::FieldFocused { tab, id, col });
                     actions.push(Action::GridKeys(tab));
                 }
@@ -1417,7 +1425,14 @@
     if terminal {
         held_copy(ctx, open);
     }
-    if !editing && any_grid {
+    // Text selected in a label (a line of the row panel's JSON tree) is
+    // what the copy copies: egui's, not the grid's cell.
+    let label_text = ctx
+        .with_plugin(|labels: &mut egui::text_selection::LabelSelectionState| {
+            labels.has_selection()
+        })
+        .unwrap_or(false);
+    if !editing && any_grid && !label_text {
         // The row's chord first: with Shift exact neither is the other's.
         // They come as the window's copy, which `presses` reads. A look
         // with no chord for them copies nothing here. A table's grid or a
@@ -1460,7 +1475,8 @@
     // that opens a field is taken before anything reads what it typed.
     if app.dialog.is_none() {
         let keyboard = !editing && grid && !tree_arrows && !focused;
-        let on_field = field.filter(|_| !editing);
+        // In a field's tree the field's keys are the tree's own.
+        let on_field = field.filter(|_| !editing && !in_json);
         editing_keys(app, ctx, (keyboard, normal), on_field, &mut actions);
     }
     // The History tab's keys that are no letters, in every look: its
@@ -1863,6 +1879,69 @@
 /// `field` is the column of the row panel's field that has the keyboard:
 /// the same keys then act on its cell, and open its editor in the panel.
 /// Its own keys step the fields and give the keyboard back to the grid.
+/// The keys of the row panel's JSON tree, where the field `field` of the
+/// table on screen has it: they are left for the tree to answer as it is
+/// drawn (`json_view::ask`). On the field itself, the key that goes into
+/// its tree, where its value is drawn as one. Returns whether the tree
+/// has the keys. While a menu is open, its keys are its own.
+fn json_keys(app: &App, ctx: &egui::Context, field: Option<usize>, normal: bool) -> bool {
+    use crate::ui::json_view::{self, Ask};
+    let (Some(col), Some((tab, id))) = (field, app.active_object()) else {
+        return false;
+    };
+    let stop = crate::ui::row_panel::field_stop(tab, id, col);
+    let (keymap, layout, scope) = (&app.keymap, app.layout(), Scope::Inspector);
+    let on = |command: Command| {
+        ctx.input_mut(|input| asked(input, keymap, layout, command, scope, normal))
+    };
+    if !json_view::has_keys(ctx, stop) {
+        if json_view::drawn(ctx, stop) && on(Command::EnterJson).fresh {
+            json_view::enter(ctx, stop);
+        }
+        return false;
+    }
+    if egui::Popup::is_any_open(ctx) {
+        return true;
+    }
+    // Each chord its way: by line, then in and up. Letters are read with
+    // the letters.
+    let ways = [
+        (Command::MoveInJson, [("up", Ask::Up), ("down", Ask::Down)]),
+        (
+            Command::StepInJson,
+            [("left", Ask::Left), ("right", Ask::Right)],
+        ),
+    ];
+    for (command, chords) in ways {
+        for keys in keymap.chords_now(layout, command, scope, normal) {
+            let way = match keys {
+                "home" => Ask::First,
+                "end" => Ask::Last,
+                _ => match chords.iter().find(|(chord, _)| *chord == keys) {
+                    Some((_, way)) => *way,
+                    None => continue,
+                },
+            };
+            let count = ctx.input_mut(|input| presses(input, layout, keys).count);
+            for _ in 0..count {
+                json_view::ask(ctx, stop, way);
+            }
+        }
+    }
+    let once = [
+        (Command::CopyJsonPath, Ask::CopyPath),
+        (Command::CopyJsonValue, Ask::CopyValue),
+        (Command::OpenJsonMenu, Ask::Menu),
+        (Command::BackToGrid, Ask::Leave),
+    ];
+    for (command, ask) in once {
+        if on(command).fresh {
+            json_view::ask(ctx, stop, ask);
+        }
+    }
+    true
+}
+
 fn editing_keys(
     app: &App,
     ctx: &egui::Context,
@@ -3002,7 +3081,13 @@
         offers(Command::ShowAllRows),
         offers(Command::RunWithoutTimeout),
     );
+    // The row panel's field whose JSON tree has the keys.
+    let json = field
+        .zip(active)
+        .map(|(col, id)| crate::ui::row_panel::field_stop(tab, id, col));
+    let in_json = json.is_some_and(|stop| crate::ui::json_view::has_keys(ctx, stop));
     let holds = |when: crate::keymap::When| match when {
+        crate::keymap::When::JsonTree => in_json,
         // The DDL view shows no row panel: its brackets are its own
         // (`]]`, `[[`), not the panel's step.
         crate::keymap::When::InspectorOpen => panel && !ddl_shows,
@@ -3650,6 +3735,39 @@
                     });
                 }
             }
+            // The row panel's JSON tree: `l` goes into it from its field,
+            // and there its letters are its own.
+            (Some(Command::EnterJson), _) => {
+                if let Some(stop) = json {
+                    crate::ui::json_view::enter(ctx, stop);
+                }
+            }
+            (
+                Some(
+                    command @ (Command::MoveInJson
+                    | Command::StepInJson
+                    | Command::FoldJsonNode
+                    | Command::CopyJsonValue
+                    | Command::CopyJsonPath),
+                ),
+                _,
+            ) => {
+                use crate::ui::json_view::Ask;
+                let ask = match (command, char) {
+                    (Command::MoveInJson, 'k') => Ask::Up,
+                    (Command::MoveInJson, 'g') => Ask::First,
+                    (Command::MoveInJson, 'G') => Ask::Last,
+                    (Command::MoveInJson, _) => Ask::Down,
+                    (Command::StepInJson, 'h') => Ask::Left,
+                    (Command::StepInJson, _) => Ask::Right,
+                    (Command::FoldJsonNode, _) => Ask::Fold,
+                    (Command::CopyJsonValue, _) => Ask::CopyValue,
+                    _ => Ask::CopyPath,
+                };
+                if let Some(stop) = json {
+                    crate::ui::json_view::ask(ctx, stop, ask);
+                }
+            }
             // On a field of the row panel `j` and `k` step the fields.
             (Some(Command::MoveField), Some(id)) => {
                 if let Some(from) = field {
````

**The status line** (`pane_hints.rs`, `workspace.rs`):

````diff
diff --git a/src/ui/pane_hints.rs b/src/ui/pane_hints.rs
--- a/src/ui/pane_hints.rs
+++ b/src/ui/pane_hints.rs
@@ -18,6 +18,8 @@
 pub enum Held {
     /// The filter field above the tree.
     Filter,
+    /// The JSON tree of a field of the row panel of the table on screen.
+    Json,
     /// A field of the row panel of the table on screen.
     Panel,
     /// The tree.
@@ -34,9 +36,13 @@
         let panel = workspace.active_tab.and_then(|id| {
             let object = workspace.object_tab(id)?;
             let columns = object.rows.value.as_ref()?.columns.len();
-            crate::ui::row_panel::focused_field(ctx, tab, id, columns)
+            let col = crate::ui::row_panel::focused_field(ctx, tab, id, columns)?;
+            Some(crate::ui::row_panel::field_stop(tab, id, col))
         });
-        if panel.is_some() {
+        if let Some(stop) = panel {
+            if crate::ui::json_view::has_keys(ctx, stop) {
+                return Self::Json;
+            }
             return Self::Panel;
         }
         if workspace.pane == Pane::Tree && !ctx.text_edit_focused() {
@@ -181,6 +187,25 @@
     hints
 }
 
+/// A field's JSON tree's, while it has the keyboard:
+/// j/k line · h/l fold · yy value · yp path · esc field.
+pub fn json_tree(keymap: &Keymap, layout: Layout, locale: Locale) -> Vec<Owned> {
+    let tree = |command| keymap.key(layout, command);
+    let word = |word: Msgid| word.say(locale).into_owned();
+    let mut hints = vec![
+        (tree(Command::MoveInJson), word(msgid("line"))),
+        (tree(Command::StepInJson), word(msgid("fold"))),
+        (tree(Command::CopyJsonValue), word(msgid("value"))),
+        (tree(Command::CopyJsonPath), word(msgid("path"))),
+        (
+            keymap.own_key_in(layout, Command::BackToGrid, Scope::Inspector),
+            word(msgid("field")),
+        ),
+    ];
+    hints.retain(|(key, _)| !key.is_empty());
+    hints
+}
+
 /// The line's hints of `owned`, to draw.
 pub fn drawn(owned: &[Owned]) -> Vec<Hint<'_>> {
     owned
diff --git a/src/ui/workspace.rs b/src/ui/workspace.rs
--- a/src/ui/workspace.rs
+++ b/src/ui/workspace.rs
@@ -3141,6 +3141,7 @@
     let held = Held::of(ui.ctx(), tab, workspace);
     let own = |editable: bool, pending: pane_hints::Pending| match held {
         Held::Filter => Some(pane_hints::filter(keymap, layout, locale)),
+        Held::Json => Some(pane_hints::json_tree(keymap, layout, locale)),
         Held::Panel => Some(pane_hints::panel(
             ui.ctx(),
             keymap,
````

- [ ] **Step 4: Make the catalogs**

Run `assets/i18n/update.sh`, which adds the eleven new messages to the template and the catalogs. Then fill them:

```bash
python3 - <<'EOF'
import pathlib
words = {
    'ru': {
        "Go into a JSON value's tree": "Перейти в дерево значения JSON",
        "Move by line in a JSON tree": "Перемещаться по строкам дерева JSON",
        "Fold, or go in or up, in a JSON tree": "Свернуть или перейти внутрь или вверх в дереве JSON",
        "Fold the JSON line's node": "Свернуть узел строки JSON",
        "Copy the JSON line's value": "Копировать значение строки JSON",
        "Copy the JSON line's path": "Копировать путь строки JSON",
        "Open the JSON line's menu": "Открыть меню строки JSON",
        "The whole document has no path": "У всего документа нет пути",
        "{path}, end": "{path}, конец",
        "path": "путь",
        "value": "значение",
    },
    'pt-BR': {
        "Go into a JSON value's tree": "Entrar na árvore de um valor JSON",
        "Move by line in a JSON tree": "Mover por linha em uma árvore JSON",
        "Fold, or go in or up, in a JSON tree": "Recolher, entrar ou subir em uma árvore JSON",
        "Fold the JSON line's node": "Recolher o nó da linha JSON",
        "Copy the JSON line's value": "Copiar o valor da linha JSON",
        "Copy the JSON line's path": "Copiar o caminho da linha JSON",
        "Open the JSON line's menu": "Abrir o menu da linha JSON",
        "The whole document has no path": "O documento inteiro não tem caminho",
        "{path}, end": "{path}, fim",
        "path": "caminho",
        "value": "valor",
    },
}
for lang, messages in words.items():
    catalog = pathlib.Path(f'assets/i18n/{lang}.po')
    text = catalog.read_text()
    for msgid, msgstr in messages.items():
        empty = f'msgid "{msgid}"\nmsgstr ""\n'
        assert text.count(empty) == 1, (lang, msgid)
        text = text.replace(empty, f'msgid "{msgid}"\nmsgstr "{msgstr}"\n')
    catalog.write_text(text)
EOF
assets/i18n/update.sh --check
```

Expected: each catalog says `2496 translated messages.`

- [ ] **Step 5: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib -- json`

Expected:

```text
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 3200 filtered out; finished in 0.77s
```

- [ ] **Step 6: Run the full check**

Expected: every step passes.

- [ ] **Step 7: Commit**

```bash
git add src/ui/json_view.rs src/ui/keys.rs src/ui/menu.rs src/ui/row_panel.rs src/ui/pane_hints.rs src/ui/workspace.rs src/ui/mod.rs assets/i18n
git commit -m "Move through the row panel's JSON tree by key, and copy a line's value or its path"
```

### Task 3: The docs say how

**Files:** Modify `docs/_reference/keyboard-shortcuts.md`, `docs/_guide/omarchy.md`, `docs/_guide/browsing-data.md`.

- [ ] **Step 1: Write the keys into the three pages**

````diff
diff --git a/docs/_guide/browsing-data.md b/docs/_guide/browsing-data.md
--- a/docs/_guide/browsing-data.md
+++ b/docs/_guide/browsing-data.md
@@ -100,6 +100,10 @@
 0, and `null` as NULL. On PostgreSQL a text column that holds JSON is cast
 to `jsonb` first.
 The whole document's first and last lines offer only **Copy value**.
+From the keyboard, press Right on a JSON field to go into its tree (`l`
+in the Omarchy look), move to a line, and copy its value with Mod+C or its
+path with Cmd+Alt+C on macOS and Ctrl+Shift+C on Windows (`yy` and `yp`);
+Shift+F10 opens its menu.
 
 A foreign key has a link next to it that opens the row it points to.
 
diff --git a/docs/_guide/omarchy.md b/docs/_guide/omarchy.md
--- a/docs/_guide/omarchy.md
+++ b/docs/_guide/omarchy.md
@@ -264,6 +264,7 @@
 | Enter, `i` | Edit the field |
 | `[` `]` | Previous and next row, while the panel shows. Where there is an error to go to, the bracket waits for the key after it: `e` goes to the error, and any other key steps the row. A key that moves then moves on from there; a key that edits, and `:`, are dropped, so the edit never lands on the row you left: press it again |
 | `za` | Fold the documents in it |
+| `l` | On a JSON field, go into its tree: there `j` `k` move by line, `gg` `G` go to the first and last, `h` `l` fold or go up and in, `za` folds the line's node, `yy` copies the line's value and `yp` its path, and Esc goes back to the field |
 | `cc`, `x`, `D`, `u` | Work on the field as they do on its cell |
 | `E` | [Export]({% link _guide/browsing-data.md %}#exporting) the panel's row alone: the float |
 | Ctrl+H | Back to the grid, on that field's cell |
diff --git a/docs/_reference/keyboard-shortcuts.md b/docs/_reference/keyboard-shortcuts.md
--- a/docs/_reference/keyboard-shortcuts.md
+++ b/docs/_reference/keyboard-shortcuts.md
@@ -143,6 +143,18 @@
 | Mod+C | Copy the selection, or the cell |
 | Mod+Shift+C | Copy the selected rows |
 | Ctrl+Cmd+1, 2, 3 on macOS, Alt+1, 2, 3 on Windows | Show the rows, the structure, the DDL |
+
+On a JSON field of the row panel, Right goes into its tree. There:
+
+| Keys | Do |
+| --- | --- |
+| Up, Down, Home, End | Move by line, the closing `}` and `]` lines too |
+| Right | Open a folded node, or go to an open one's first child |
+| Left | Fold an open node, or go up to its parent. On the folded root, back to the field |
+| Mod+C | [Copy the line's value]({% link _guide/browsing-data.md %}#the-row-panel) |
+| Cmd+Alt+C on macOS, Ctrl+Shift+C on Windows | Copy the line's path |
+| Shift+F10 | Open the line's menu |
+| Esc | Back to the field |
 
 In a table's [Structure view]({% link _guide/browsing-data.md %}#structure):
 
````

- [ ] **Step 2: Run the full check, and the website's**

Run the full check, then `cd docs && bin/check` (as `docs.yml` does on the pull request).

Expected: every step passes; `HTML-Proofer finished successfully.`

- [ ] **Step 3: Commit**

```bash
git add docs/_reference/keyboard-shortcuts.md docs/_guide/omarchy.md docs/_guide/browsing-data.md
git commit -m "Say in the docs how to move through a JSON value's tree by key"
```

## Not done in this plan

- **The hand test, in both looks**, on a real backend with the Bookshop demo database, against the boards `MacJsonKeys` and `OmarchyJsonKeys` (canvas version 233):
  - Go into `book_covers.image_data`'s tree.
  - Walk it, fold and unfold it, and copy a value and a path from a value, from an object, from its closing line and from the root.
  - Open the menu with Shift+F10 on macOS and Windows.
  - Drag-select a line and copy it.
  - Step to another row.
  - Listen with VoiceOver or NVDA.

  The by-eye look of the ring and the menu's keys is not covered by the tests.
- **The tree's keys can't be rebound** in Settings › Keyboard: they hold under a condition, as every such key does.
- **The Brazilian Portuguese** of the eleven new messages needs a native speaker's review.
- **A rebase onto `main`** once run 1 (#400) is merged. This branch carries run 1's commits until then.
