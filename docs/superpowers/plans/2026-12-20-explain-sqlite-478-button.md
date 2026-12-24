# SQLite's plan as a tree (#478), step 2: the Explain button — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** On a SQLite connection the SQL editor has the Explain button with one mode. It sends `EXPLAIN QUERY PLAN` before the statement at the caret, and the plan shows as the tree step 1 drew.

**Architecture:** `tabletist_db::plan` gains `analyzes(dialect)`, and `Explain::prefix` gives SQLite's words for Explain alone. The workspace's `explains()` takes SQLite in. The app sends Explain on SQLite whatever mode PostgreSQL's menu picked, says that SQLite has no Explain analyze when asked for one, and opens no menu. The split button draws without its ▾ when there is one mode, and takes its hover text from the toolbar.

**Tech Stack:** Rust, egui (headless `Harness` tests), GNU gettext.

**Issue:** igor-alexandrov/tabletist#478, which this step closes. **Base:** main at `8a133256`, after step 1 (#483) merged.

---

## Decided before code

Row 6 of the seven Igor accepted on 2026-12-19 (canvas group "SQLite plan, shape only (#478)", boards `MacPlanSqlite` and `OmarchyPlanSqlite`): "Explain button with one mode: no ▾, always "Explain". ⌥⌘E says SQLite has no Explain analyze; Omarchy ctrl+shift+e does nothing." The boards' hover text is "SQLite's query plan: nothing runs". This step has no departures.

Found while building: in the smallest window beside the widest sidebar, the toolbar pushed Limit and Timeout off rather than give up the Explain button. This was already so on PostgreSQL, but the test that guards it ran on the fixture connection, SQLite, which had no button until now. The fit now has one last step that leaves the Explain button out, in both toolbars: its key still explains, and the menus alone set the limit and the timeout. It is no departure from the boards, which do not draw so narrow a window.

The run is sent read-only, as PostgreSQL's Explain is. `EXPLAIN QUERY PLAN` only reads, so the tab's switch does not matter. Results names it as PostgreSQL's plain Explain: "Explain · statement at line N · time".

## Files

| File | What changes |
|---|---|
| `crates/tabletist-db/src/plan/explain.rs`, `plan.rs` | SQLite's prefix; `analyzes` |
| `crates/tabletist-core/src/model.rs` | `explains()` is true on SQLite |
| `src/app.rs` | `explain_statement` picks Explain on SQLite, and says no to Explain analyze; `open_explain_menu` needs a second mode |
| `src/ui/explain_button.rs` | `Split::menu` and `Split::hover`; no ▾ without a menu |
| `src/ui/sql_editor.rs` | the face, the ▾ and the hover text by engine; the button gives way before the menus |
| `src/ui/mod.rs`, `src/ui/sql_results.rs` | tests that took the SQLite fixture as having no button |
| `src/ui/explain_button_tests.rs`, `src/ui/plan_view_tests.rs` | headless tests in every look |
| `assets/i18n/*` | two messages |
| `docs/src/content/docs/sql-editor.md` | the button on SQLite |

Cargo is `~/.cargo/bin/cargo`, with `CARGO_TARGET_DIR` at the worktree's own `target/`.

---

### Task 1: SQLite's words, and which engines analyze

**Files:** Modify `crates/tabletist-db/src/plan/explain.rs`, `crates/tabletist-db/src/plan.rs`.

- [ ] **Step 1: Write the failing tests** (in `explain.rs`'s `tests`)

```diff
--- a/crates/tabletist-db/src/plan/explain.rs
+++ b/crates/tabletist-db/src/plan/explain.rs
@@ -93,18 +105,30 @@ mod tests {
     }
 
     #[test]
-    fn only_postgres_is_explained() {
+    fn only_postgres_and_sqlite_are_explained() {
         let statement = at("SELECT 1", 0);
-        for dialect in [
-            Dialect::MySql,
-            Dialect::Sqlite,
-            Dialect::BigQuery,
-            Dialect::DuckDb,
-        ] {
-            assert_eq!(explained(dialect, &statement, Explain::Analyze), None);
+        for dialect in [Dialect::MySql, Dialect::BigQuery, Dialect::DuckDb] {
+            for how in [Explain::Analyze, Explain::Estimate] {
+                assert_eq!(explained(dialect, &statement, how), None);
+            }
         }
     }
 
+    #[test]
+    fn sqlite_is_asked_for_its_query_plan_and_never_analyzed() {
+        let all = statements(Dialect::Sqlite, "SELECT 1;\nSELECT title FROM books;");
+        let statement = statement_at(&all, 12).cloned().unwrap();
+        let sent = explained(Dialect::Sqlite, &statement, Explain::Estimate).unwrap();
+        assert_eq!(sent.text, "EXPLAIN QUERY PLAN SELECT title FROM books");
+        assert_eq!(sent.range, statement.range);
+        assert_eq!(
+            explained(Dialect::Sqlite, &statement, Explain::Analyze),
+            None
+        );
+        assert!(analyzes(Dialect::Postgres));
+        assert!(!analyzes(Dialect::Sqlite));
+    }
+
     #[test]
     fn a_position_in_what_was_sent_is_one_in_the_statement() {
         let prefix = "EXPLAIN (ANALYZE, BUFFERS) ".chars().count();
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-db --lib plan::explain`
Expected: a compile error, `cannot find function \`analyzes\``.

- [ ] **Step 3: Write the code**

```diff
--- a/crates/tabletist-db/src/plan/explain.rs
+++ b/crates/tabletist-db/src/plan/explain.rs
@@ -1,6 +1,7 @@
 //! The statement the Explain button sends: the one at the caret, wrapped
-//! in PostgreSQL's `EXPLAIN`, and where an error PostgreSQL places in what
-//! was sent falls in the statement the editor holds.
+//! in PostgreSQL's `EXPLAIN` or SQLite's `EXPLAIN QUERY PLAN`, and where
+//! an error PostgreSQL places in what was sent falls in the statement the
+//! editor holds.
 
 use crate::Dialect;
 use crate::sql::{Statement, words};
@@ -18,16 +19,17 @@ pub enum Explain {
 
 impl Explain {
     /// The words put before the statement on `dialect`, or `None` where
-    /// the button explains nothing: every engine but PostgreSQL, whose
-    /// plans the plan view reads. Text, never `FORMAT JSON`: Raw shows
-    /// PostgreSQL's own words (the spec's Decision 7).
+    /// the button explains nothing: every engine but PostgreSQL and
+    /// SQLite, whose plans the plan view reads. Text, never `FORMAT JSON`:
+    /// Raw shows PostgreSQL's own words (the spec's Decision 7). SQLite
+    /// has its query plan alone, and no Explain analyze.
     pub fn prefix(self, dialect: Dialect) -> Option<&'static str> {
-        match dialect {
-            Dialect::Postgres => Some(match self {
-                Self::Analyze => "EXPLAIN (ANALYZE, BUFFERS) ",
-                Self::Estimate => "EXPLAIN ",
-            }),
-            Dialect::MySql | Dialect::Sqlite | Dialect::BigQuery | Dialect::DuckDb => None,
+        match (dialect, self) {
+            (Dialect::Postgres, Self::Analyze) => Some("EXPLAIN (ANALYZE, BUFFERS) "),
+            (Dialect::Postgres, Self::Estimate) => Some("EXPLAIN "),
+            (Dialect::Sqlite, Self::Estimate) => Some("EXPLAIN QUERY PLAN "),
+            (Dialect::Sqlite, Self::Analyze)
+            | (Dialect::MySql | Dialect::BigQuery | Dialect::DuckDb, _) => None,
         }
     }
 
@@ -42,6 +44,16 @@ impl Explain {
     }
 }
 
+/// Whether the Explain button has Explain analyze on `dialect`, and so
+/// two modes and a menu of them: PostgreSQL's. SQLite's button has one
+/// mode, Explain.
+pub fn analyzes(dialect: Dialect) -> bool {
+    match dialect {
+        Dialect::Postgres => true,
+        Dialect::Sqlite | Dialect::MySql | Dialect::BigQuery | Dialect::DuckDb => false,
+    }
+}
+
 /// `statement` wrapped as `how` asks, on `dialect`: the text sent, with
 /// the statement's place in the editor (its range and lines) kept. `None`
 /// where the button explains nothing.
```

```diff
--- a/crates/tabletist-db/src/plan.rs
+++ b/crates/tabletist-db/src/plan.rs
@@ -11,7 +11,7 @@ mod text;
 
 use crate::{ColumnMeta, Dialect, Value};
 
-pub use explain::{Explain, explained, is_explain};
+pub use explain::{Explain, analyzes, explained, is_explain};
 
 /// How far off an estimate must be, either way, to be marked.
 pub const FAR_OFF: f64 = 10.0;
```

- [ ] **Step 4: Run them to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-db --lib plan::explain`
Expected: `test result: ok. 5 passed`.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-db/src/plan/explain.rs crates/tabletist-db/src/plan.rs
git commit -m "Explain on SQLite asks for its query plan"
```

### Task 2: The button on SQLite, with one mode

**Files:** Modify `crates/tabletist-core/src/model.rs`, `src/app.rs`, `src/ui/explain_button.rs`, `src/ui/sql_editor.rs`. Test `src/ui/explain_button_tests.rs`, `src/ui/plan_view_tests.rs`.

- [ ] **Step 1: Write the failing tests**

`src/ui/explain_button_tests.rs`. The old `there_is_no_button_off_postgres` used the fake connection, which is SQLite, so it now runs on MySQL:

```diff
--- a/src/ui/explain_button_tests.rs
+++ b/src/ui/explain_button_tests.rs
@@ -12,10 +12,15 @@ use crate::theme::Look;
 /// A SQL editor on PostgreSQL in `look` with `text` typed, the script
 /// holding the keyboard.
 pub(crate) fn editor(look: Look, text: &str) -> (Harness, ConnTabId) {
+    editor_on(Driver::Postgres, look, text)
+}
+
+/// [`editor`] on `driver`.
+fn editor_on(driver: Driver, look: Look, text: &str) -> (Harness, ConnTabId) {
     let mut harness = Harness::new();
     harness.set_look(look);
     let tab = harness.connect_fake();
-    harness.app.workspace_mut(tab).unwrap().driver = Driver::Postgres;
+    harness.app.workspace_mut(tab).unwrap().driver = driver;
     harness.press(Key::T, Modifiers::COMMAND);
     harness.frame(vec![egui::Event::Paste(text.into())]);
     harness.settle();
@@ -81,17 +86,94 @@ fn the_face_names_the_mode_picked_last_and_runs_it() {
 }
 
 #[test]
-fn there_is_no_button_off_postgres() {
+fn there_is_no_button_off_postgres_and_sqlite() {
     for look in Look::ALL {
-        let mut harness = Harness::new();
-        harness.set_look(look);
-        let _tab = harness.connect_fake();
-        harness.press(Key::T, Modifiers::COMMAND);
+        let (mut harness, _tab) = editor_on(Driver::MySql, look, "SELECT 1");
         harness.settle();
-        assert!(!harness.has("Explain analyze") && !harness.has("explain analyze"));
+        for face in ["Explain analyze", "Explain"] {
+            assert!(!harness.has(face) && !harness.has(&face.to_lowercase()));
+        }
+        // Its keys send nothing either.
+        let explain = if look.terminal {
+            Modifiers::CTRL
+        } else {
+            Modifiers::COMMAND
+        };
+        harness.press(Key::E, explain);
+        assert_eq!(runs(&harness), 0, "{}", look.name);
     }
 }
 
+#[test]
+fn sqlite_s_button_has_one_mode_and_asks_for_the_query_plan() {
+    for look in Look::ALL {
+        let (mut harness, _tab) = editor_on(Driver::Sqlite, look, "SELECT 1");
+        // Whatever PostgreSQL's menu picked last, the face is Explain.
+        harness.app.explain = Explain::Analyze;
+        let face = if look.terminal { "explain" } else { "Explain" };
+        assert!(shows(&mut harness, face), "{}", look.name);
+        assert!(
+            !harness.has(&look.label("Explain analyze")),
+            "{}",
+            look.name
+        );
+        assert!(
+            !harness.has(&look.label("Explain mode")),
+            "no ▾ in {}",
+            look.name
+        );
+        harness.click(face);
+        harness.settle();
+        assert_eq!(
+            sent_text(&harness),
+            "EXPLAIN QUERY PLAN SELECT 1",
+            "{}",
+            look.name
+        );
+        // A plan of SQLite's steps comes back, and Results says the run
+        // was the button's Explain.
+        harness.answer_sql(
+            Ok(crate::testing::script_outcome(vec![
+                crate::ui::plan_view_tests::sqlite_steps(),
+            ])),
+            None,
+        );
+        let said = look.label("Explain · statement at line 1 · 14 ms");
+        assert!(
+            shows(&mut harness, &said),
+            "{}: {:?}",
+            look.name,
+            harness.painted
+        );
+        assert!(shows(&mut harness, &look.label("Steps")), "{}", look.name);
+    }
+}
+
+#[test]
+fn sqlite_s_keys_explain_and_say_there_is_no_explain_analyze() {
+    // macOS: ⌘E explains, ⌥⌘E sends nothing and says why.
+    let (mut harness, _tab) = editor_on(Driver::Sqlite, Look::macos(), "SELECT 1");
+    harness.app.explain = Explain::Analyze;
+    harness.press(Key::E, Modifiers::COMMAND);
+    assert_eq!(sent_text(&harness), "EXPLAIN QUERY PLAN SELECT 1");
+    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
+    harness.press(Key::E, Modifiers::COMMAND | Modifiers::ALT);
+    assert_eq!(runs(&harness), 1);
+    assert_eq!(
+        crate::ui::toast::said(&harness.ctx).as_deref(),
+        Some("SQLite has no Explain analyze")
+    );
+    // Omarchy: ctrl+e explains, and ctrl+shift+e opens no menu.
+    let (mut harness, _tab) = editor_on(Driver::Sqlite, Look::omarchy(), "SELECT 1");
+    harness.press(Key::E, Modifiers::CTRL);
+    assert_eq!(sent_text(&harness), "EXPLAIN QUERY PLAN SELECT 1");
+    harness.answer_sql(Ok(crate::testing::script_outcome(vec![])), None);
+    harness.press(Key::E, Modifiers::CTRL | Modifiers::SHIFT);
+    harness.settle();
+    assert!(harness.app.dialog.is_none());
+    assert_eq!(runs(&harness), 1);
+}
+
 #[test]
 fn the_menu_opens_from_its_chevron_and_picks_by_click_and_by_key() {
     for look in Look::ALL {
```

`src/ui/plan_view_tests.rs` lends them its SQLite steps:

```diff
--- a/src/ui/plan_view_tests.rs
+++ b/src/ui/plan_view_tests.rs
@@ -1174,7 +1174,7 @@ fn only_the_lines_in_view_are_built() {
 
 /// SQLite's answer to `EXPLAIN QUERY PLAN` for the Bookshop's covers by
 /// publisher: a row per step, its id, its parent's and its words.
-fn sqlite_steps() -> StatementOutcome {
+pub(crate) fn sqlite_steps() -> StatementOutcome {
     let steps: [(i64, i64, &str); 9] = [
         (
             7,
```

Three UI tests ran on the fixture connection, SQLite, and took it as having no button. Tab now meets Explain after Run all; the Results hint test no longer looks for "Explain", which is now the toolbar's button; and the smallest-window test, unchanged, guards the fallback above:

```diff
--- a/src/ui/mod.rs
+++ b/src/ui/mod.rs
@@ -6901,7 +6901,7 @@ value_tags   = true
         for look in crate::theme::Look::ALL {
             let (mut harness, _tab) = sql_harness(look);
             // The terminal's toolbar leads with its menus, the others'
-            // with Run. On this connection, which opens read-only, the
+            // with Run, Run all and Explain (the fixture is SQLite). On this connection, which opens read-only, the
             // switch's Read-write segment cannot be picked: the keyboard
             // stops on it to read why. Ask comes after the buttons that
             // run.
@@ -6911,6 +6911,7 @@ value_tags   = true
                 &[
                     "Run",
                     "Run all",
+                    "Explain",
                     "Ask",
                     "Format",
                     "Read-write",
```

```diff
--- a/src/ui/sql_results.rs
+++ b/src/ui/sql_results.rs
@@ -2584,8 +2584,10 @@ mod tests {
             // The messages have nothing to list yet either.
             show_pane(&mut harness, tab, ResultPane::Messages);
             assert!(harness.has(&hint), "{}", look.name);
-            // What later versions add is absent, not disabled.
-            for name in ["Explain", "History", "Copy", "Export"] {
+            // What later versions add is absent, not disabled. (The
+            // toolbar's Explain button, on this SQLite fixture, is not
+            // the results'.)
+            for name in ["History", "Copy", "Export"] {
                 assert!(!harness.has(name), "{name} in {}", look.name);
             }
             let reads = if look.terminal {
```

The core test and the app test, whose fixture connection is SQLite and now has the button:

```diff
--- a/crates/tabletist-core/src/model.rs
+++ b/crates/tabletist-core/src/model.rs
@@ -8767,7 +8766,7 @@ mod tests {
     }
 
     #[test]
-    fn only_postgres_explains() {
+    fn postgres_and_sqlite_explain() {
         let mut workspace = crate::fixtures::workspace();
         for driver in [
             tabletist_db::Driver::Postgres,
@@ -8780,7 +8779,10 @@ mod tests {
             workspace.driver = driver;
             assert_eq!(
                 workspace.explains(),
-                driver == tabletist_db::Driver::Postgres
+                matches!(
+                    driver,
+                    tabletist_db::Driver::Postgres | tabletist_db::Driver::Sqlite
+                )
             );
         }
     }
```

```diff
--- a/src/app.rs
+++ b/src/app.rs
@@ -16655,10 +16673,10 @@ masked = ["orders.email"]
     }
 
     #[test]
-    fn explain_sends_nothing_off_postgres_or_for_an_explain() {
+    fn explain_sends_nothing_off_postgres_and_sqlite_or_for_an_explain() {
         let mut harness = Harness::new();
-        // The fixture connection is SQLite.
         let (tab, id) = new_sql(&mut harness);
+        harness.app.workspace_mut(tab).unwrap().driver = tabletist_db::Driver::MySql;
         type_sql(&mut harness, tab, id, "SELECT 1", 0);
         let sent = harness.app.backend.sent.len();
         explain(&mut harness, tab, id, None);
```

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked --lib explain`
Expected: FAIL. `sqlite_s_button_has_one_mode_and_asks_for_the_query_plan` finds no "Explain" face, and `sqlite_s_keys_explain_and_say_there_is_no_explain_analyze` finds nothing sent.

- [ ] **Step 3: Write the code**

```diff
--- a/crates/tabletist-core/src/model.rs
+++ b/crates/tabletist-core/src/model.rs
@@ -7977,13 +7977,12 @@ impl Workspace {
     }
 
     /// Whether the SQL editors of this workspace have the Explain button:
-    /// PostgreSQL's plans are the ones the plan view reads. MySQL and
-    /// SQLite plans are later issues.
+    /// PostgreSQL's plans and SQLite's are the ones the plan view reads.
+    /// MySQL's is a later issue.
     pub fn explains(&self) -> bool {
         match self.driver {
-            tabletist_db::Driver::Postgres => true,
+            tabletist_db::Driver::Postgres | tabletist_db::Driver::Sqlite => true,
             tabletist_db::Driver::MySql
-            | tabletist_db::Driver::Sqlite
             | tabletist_db::Driver::BigQuery
             | tabletist_db::Driver::Redis
             | tabletist_db::Driver::Files => false,
```

```diff
--- a/src/app.rs
+++ b/src/app.rs
@@ -8686,8 +8686,9 @@ impl App {
     }
 
     /// Explains the statement at the editor's caret as `how` asks, or in
-    /// the mode picked last. Only on PostgreSQL, whose plans the plan view
-    /// reads, and only what Run would send now: a connected session, no
+    /// the mode picked last. Only on PostgreSQL and SQLite, whose plans
+    /// the plan view reads; SQLite has one mode, Explain, and asking it
+    /// for Explain analyze says so in the status line, and only what Run would send now: a connected session, no
     /// read-write run in flight, no question open. Explain analyze runs
     /// it read-only whatever the tab's switch says. PostgreSQL refuses a
     /// write there (SQLSTATE 25006), and the app asks before running it
@@ -8699,7 +8700,6 @@ impl App {
         id: TabId,
         how: Option<tabletist_db::plan::Explain>,
     ) {
-        let how = how.unwrap_or(self.explain);
         let Some(workspace) = self.workspace(tab) else {
             return;
         };
@@ -8715,6 +8715,18 @@ impl App {
         if sql.is_writing() {
             return;
         }
+        // One mode where there is no Explain analyze: Explain.
+        let analyzes = tabletist_db::plan::analyzes(dialect);
+        let how = match how {
+            Some(how) => how,
+            None if analyzes => self.explain,
+            None => tabletist_db::plan::Explain::Estimate,
+        };
+        if how == tabletist_db::plan::Explain::Analyze && !analyzes {
+            let said = crate::i18n::gettext(self.locale, "SQLite has no Explain analyze");
+            self.said = Some(said.into_owned());
+            return;
+        }
         // The statement at the caret, as Run picks it: a selection and the
         // whole-tab setting are Run's, and Explain explains one statement.
         let statements = tabletist_db::sql::statements(dialect, &sql.text);
@@ -8747,8 +8759,8 @@ impl App {
     }
 
     /// Opens the Explain button's menu over the editor, its keys on the
-    /// mode in use. Not while another dialog is open, nor off PostgreSQL,
-    /// nor while the editor's read-write run is in flight: a pick would
+    /// mode in use. Not while another dialog is open, nor off PostgreSQL
+    /// (SQLite's button has one mode, and no menu), nor while the editor's read-write run is in flight: a pick would
     /// run nothing then.
     fn open_explain_menu(&mut self, tab: ConnTabId, id: TabId) {
         if self.dialog.is_some() {
@@ -8761,6 +8773,12 @@ impl App {
         let Some(workspace) = self
             .workspace_mut(tab)
             .filter(|workspace| workspace.explains())
+            .filter(|workspace| {
+                workspace
+                    .driver
+                    .dialect()
+                    .is_some_and(tabletist_db::plan::analyzes)
+            })
         else {
             return;
         };
```

```diff
--- a/src/ui/explain_button.rs
+++ b/src/ui/explain_button.rs
@@ -2,7 +2,8 @@
 //!
 //! macOS and Windows: one bordered button, 32 high, its face the mode
 //! picked last with its key (`Explain analyze ⌘E`), a rule, and ▾. The
-//! terminal: `explain analyze ctrl+e` and ▾ in a 1 pt border.
+//! terminal: `explain analyze ctrl+e` and ▾ in a 1 pt border. Where the
+//! engine has one mode (SQLite's Explain), the face alone, with no ▾.
 //!
 //! The menu hangs under the ▾. It is a dialog with keys of its own, as
 //! Copy as is: macOS's rows say what each mode does on a line under its
@@ -57,6 +58,10 @@ pub enum Pressed {
 pub struct Split<'a> {
     /// The face's words, as the look writes them.
     pub face: &'a str,
+    /// Whether it has the ▾ and its menu: not with one mode.
+    pub menu: bool,
+    /// What the face says under the pointer.
+    pub hover: &'a str,
     /// The face's key (⌘E, `ctrl+e`), where the toolbar has room for it.
     pub key: Option<&'a Written>,
     /// Why the face cannot be pressed (a read-write run is in flight).
@@ -85,7 +90,12 @@ pub fn width(ui: &Ui, split: &Split<'_>, look: &Look) -> f32 {
         (12.0, 10.0)
     };
     let face = measure(widgets::body(look), split.face);
-    (1.0 + left + face + key + right + 1.0 + chevron_width(ui, look) + 1.0).ceil()
+    let chevron = if split.menu {
+        1.0 + chevron_width(ui, look)
+    } else {
+        0.0
+    };
+    (1.0 + left + face + key + right + chevron + 1.0).ceil()
 }
 
 /// Draws the split button in `rect`, and says which half was pressed.
@@ -99,12 +109,17 @@ pub fn show(
     palette: &Palette,
     locale: Locale,
 ) -> Option<Pressed> {
-    let chevron = Rect::from_min_max(
-        pos2(rect.right() - chevron_width(ui, look) - 1.0, rect.top()),
-        rect.max,
-    );
+    // With one mode the face takes it all, and the ▾'s place is nothing.
+    let chevron_left = if split.menu {
+        rect.right() - chevron_width(ui, look) - 1.0
+    } else {
+        rect.right()
+    };
+    let chevron = Rect::from_min_max(pos2(chevron_left, rect.top()), rect.max);
     let face = Rect::from_min_max(rect.min, pos2(chevron.left(), rect.bottom()));
-    keep_anchor(ui.ctx(), chevron);
+    if split.menu {
+        keep_anchor(ui.ctx(), chevron);
+    }
     // The ▾ with the face: a mode picked while neither can run would run
     // nothing, and change the face for later.
     let enabled = split.disabled.is_none();
@@ -114,10 +129,13 @@ pub fn show(
         Sense::hover()
     };
     let face_response = ui.interact(face, Id::unique(("explain-face", tab.0, id.0)), sense);
-    let chevron_response = ui.interact(chevron, Id::unique(("explain-menu", tab.0, id.0)), sense);
     face_response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, split.face));
-    let mode_name = look.label(&gettext(locale, "Explain mode"));
-    chevron_response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &mode_name));
+    let chevron_response = split.menu.then(|| {
+        let response = ui.interact(chevron, Id::unique(("explain-menu", tab.0, id.0)), sense);
+        let mode_name = look.label(&gettext(locale, "Explain mode"));
+        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &mode_name));
+        response
+    });
     let painter = ui.painter();
     let corner: u8 = if look.terminal { 3 } else { 8 };
     let border = if look.terminal {
@@ -127,7 +145,12 @@ pub fn show(
     };
     let hover = |response: &Response| response.hovered() && !look.terminal;
     painter.rect_filled(rect, corner, palette.window);
-    for (half, response) in [(face, &face_response), (chevron, &chevron_response)] {
+    let halves = std::iter::once((face, &face_response)).chain(
+        chevron_response
+            .as_ref()
+            .map(|response| (chevron, response)),
+    );
+    for (half, response) in halves {
         if hover(response) {
             painter.rect_filled(half, corner, palette.panel);
         }
@@ -138,12 +161,14 @@ pub fn show(
         Stroke::new(widgets::hairline(ui), border),
         StrokeKind::Inside,
     );
-    widgets::vline(
-        ui,
-        chevron.left() + 0.5,
-        egui::Rangef::new(rect.top() + 1.0, rect.bottom() - 1.0),
-        border,
-    );
+    if split.menu {
+        widgets::vline(
+            ui,
+            chevron.left() + 0.5,
+            egui::Rangef::new(rect.top() + 1.0, rect.bottom() - 1.0),
+            border,
+        );
+    }
     let center = rect.center().y;
     let ink = match (enabled, look.terminal) {
         (false, _) => palette.dim,
@@ -164,7 +189,7 @@ pub fn show(
         let key_text = Text::one(look, widgets::secondary(look), key.as_str(), key_ink);
         widgets::paint_text(ui, x, center, key_text);
     }
-    if look.terminal {
+    if split.menu && look.terminal {
         let glyph_ink = if enabled {
             palette.secondary
         } else {
@@ -172,7 +197,7 @@ pub fn show(
         };
         let glyph = Text::one(look, TextRole::OBody, "▾", glyph_ink);
         widgets::paint_text(ui, chevron.left() + 7.0, center, glyph);
-    } else {
+    } else if split.menu {
         Icon::ChevronDown.image(palette.dim, 10.0).paint_at(
             ui,
             Rect::from_center_size(chevron.center(), vec2(10.0, 10.0)),
@@ -180,19 +205,13 @@ pub fn show(
     }
     let radius = if look.terminal { 0 } else { corner };
     focus::hint(ui, &face_response, face, focus::Ring::Outer { radius });
-    focus::hint(
-        ui,
-        &chevron_response,
-        chevron,
-        focus::Ring::Outer { radius },
-    );
-    let face_response = match split.disabled {
-        Some(reason) => face_response.on_hover_text(reason),
-        None => face_response.on_hover_text(gettext(locale, "Explain the statement at the cursor")),
-    };
+    if let Some(chevron_response) = &chevron_response {
+        focus::hint(ui, chevron_response, chevron, focus::Ring::Outer { radius });
+    }
+    let face_response = face_response.on_hover_text(split.disabled.unwrap_or(split.hover));
     if face_response.clicked() {
         Some(Pressed::Face)
-    } else if chevron_response.clicked() {
+    } else if chevron_response.is_some_and(|response| response.clicked()) {
         Some(Pressed::Menu)
     } else {
         None
```

```diff
--- a/src/ui/sql_editor.rs
+++ b/src/ui/sql_editor.rs
@@ -370,9 +370,10 @@ struct Bar<'a> {
     mode: RunMode,
     /// Whether the switch changes that, or why the editor cannot write.
     writes: Result<(), NoWrites>,
-    /// The Explain button's face, where the editor has one (PostgreSQL),
-    /// as the look writes it.
-    explain: Option<&'a str>,
+    /// The Explain button, where the editor has one (PostgreSQL and
+    /// SQLite): its face as the look writes it, whether it has the menu,
+    /// and what the face says under the pointer.
+    explain: Option<(&'a str, bool, &'a str)>,
     locale: Locale,
     look: &'a Look,
     palette: &'a Palette,
@@ -417,7 +418,23 @@ fn toolbar(
         full: timeout_text(secs, false, &look, locale),
         short: timeout_text(secs, true, &look, locale),
     };
+    // SQLite's button has one mode, Explain, and no menu.
+    let menu = workspace
+        .driver
+        .dialect()
+        .is_some_and(tabletist_db::plan::analyzes);
+    let explain = if menu {
+        explain
+    } else {
+        tabletist_db::plan::Explain::Estimate
+    };
     let explain_face = look.label(&explain_button::name(explain).say(locale));
+    let explain_hover = if menu {
+        gettext(locale, "Explain the statement at the cursor")
+    } else {
+        // Translators: the hover text of SQLite's Explain button.
+        gettext(locale, "SQLite's query plan: nothing runs")
+    };
     let bar = Bar {
         tab,
         id,
@@ -438,7 +455,9 @@ fn toolbar(
         asks: crate::app::ask::offered(settings, workspace),
         mode,
         writes,
-        explain: workspace.explains().then_some(explain_face.as_str()),
+        explain: workspace
+            .explains()
+            .then_some((explain_face.as_str(), menu, &*explain_hover)),
         locale,
         look: &look,
         palette: &palette,
@@ -944,11 +963,14 @@ fn mac_toolbar(ui: &mut Ui, rect: Rect, bar: &Bar<'_>, actions: &mut Vec<Action>
     // The Explain button, after Run all: its key goes with the others'.
     let explain_key = crate::ui::keys::written(ui.ctx(), look, Command::Explain);
     let explain_split = |keys: bool| {
-        bar.explain.map(|face| explain_button::Split {
-            face,
-            key: keys.then_some(&explain_key),
-            disabled: None,
-        })
+        bar.explain
+            .map(|(face, menu, hover)| explain_button::Split {
+                face,
+                menu,
+                hover,
+                key: keys.then_some(&explain_key),
+                disabled: None,
+            })
     };
     let explain_widths = [false, true].map(|keys| {
         explain_split(keys).map_or(0.0, |split| 8.0 + explain_button::width(ui, &split, look))
@@ -956,38 +978,45 @@ fn mac_toolbar(ui: &mut Ui, rect: Rect, bar: &Bar<'_>, actions: &mut Vec<Action>
     let room = right - left;
     // The divider before Format: a rule 20 tall with 4 at its sides.
     let divider = 4.0 + 1.0 + 4.0;
-    let needs = |shape: usize, switch: bool, keys: bool, format: bool, asks: bool| {
-        let [run, all, format_width] = widths[usize::from(keys)];
-        let format = if format {
-            8.0 + divider + 8.0 + format_width
-        } else {
-            0.0
+    let needs =
+        |(shape, switch, keys, format, asks, explains): (usize, bool, bool, bool, bool, bool)| {
+            let [run, all, format_width] = widths[usize::from(keys)];
+            let format = if format {
+                8.0 + divider + 8.0 + format_width
+            } else {
+                0.0
+            };
+            let asks = if asks && bar.asks {
+                8.0 + ask_widths[usize::from(keys)]
+            } else {
+                0.0
+            };
+            let switch = if switch { note_width + 8.0 } else { 0.0 };
+            let between = if shapes[shape].chevron { 16.0 } else { 8.0 };
+            let menus = menu_sizes[shape].iter().sum::<f32>();
+            let explains = if explains {
+                explain_widths[usize::from(keys)]
+            } else {
+                0.0
+            };
+            run + 8.0 + all + explains + asks + format + between + switch + menus + 8.0
         };
-        let asks = if asks && bar.asks {
-            8.0 + ask_widths[usize::from(keys)]
-        } else {
-            0.0
-        };
-        let switch = if switch { note_width + 8.0 } else { 0.0 };
-        let between = if shapes[shape].chevron { 16.0 } else { 8.0 };
-        let menus = menu_sizes[shape].iter().sum::<f32>();
-        let explains = explain_widths[usize::from(keys)];
-        run + 8.0 + all + explains + asks + format + between + switch + menus + 8.0
-    };
+    // The Explain button goes last before the menus would: its key
+    // explains too, and the menus alone set the limit and the timeout.
     let fit = [
-        (0, true, true, true, true),
-        (0, true, false, true, true),
-        (0, false, false, true, true),
-        (0, false, false, false, true),
-        (0, false, false, false, false),
-        (1, false, false, false, false),
-        (2, false, false, false, false),
+        (0, true, true, true, true, true),
+        (0, true, false, true, true, true),
+        (0, false, false, true, true, true),
+        (0, false, false, false, true, true),
+        (0, false, false, false, false, true),
+        (1, false, false, false, false, true),
+        (2, false, false, false, false, true),
+        (2, false, false, false, false, false),
     ]
     .into_iter()
-    .find(|(shape, switch, keys, format, asks)| {
-        needs(*shape, *switch, *keys, *format, *asks) <= room
-    });
-    let keys = fit.is_some_and(|(_, _, keys, _, _)| keys);
+    .find(|fit| needs(*fit) <= room);
+    let keys = fit.is_some_and(|(_, _, keys, ..)| keys);
+    let explains = fit.is_none_or(|(.., explains)| explains);
     // Where each piece sits, then the pieces from left to right: the Tab
     // key and screen readers meet them in the order they are made.
     let [run, all, format] = buttons(keys);
@@ -998,13 +1027,13 @@ fn mac_toolbar(ui: &mut Ui, rect: Rect, bar: &Bar<'_>, actions: &mut Vec<Action>
     run_button(ui, run, run_place, false, bar, actions);
     run_button(ui, all, all_place, true, bar, actions);
     let mut after = all_place.right();
-    if let Some(split) = explain_split(keys) {
+    if let Some(split) = explain_split(keys).filter(|_| explains) {
         let width = explain_widths[usize::from(keys)] - 8.0;
         let explain_place = place(after + 8.0, width);
         explain_pressed(ui, explain_place, &split, bar, actions);
         after = explain_place.right();
     }
-    let Some((shape, switched, _, formats, asks)) = fit else {
+    let Some((shape, switched, _, formats, asks, _)) = fit else {
         return;
     };
     // Ask, after the buttons that run and before the divider.
@@ -1119,38 +1148,49 @@ fn terminal_toolbar(ui: &mut Ui, rect: Rect, bar: &Bar<'_>, actions: &mut Vec<Ac
     // The Explain button, rightmost after `run all`.
     let explain_key = crate::ui::keys::written(ui.ctx(), look, Command::Explain);
     let explain_split = |keys: bool| {
-        bar.explain.map(|face| explain_button::Split {
-            face,
-            key: keys.then_some(&explain_key),
-            disabled: None,
-        })
+        bar.explain
+            .map(|(face, menu, hover)| explain_button::Split {
+                face,
+                menu,
+                hover,
+                key: keys.then_some(&explain_key),
+                disabled: None,
+            })
     };
     let explain_widths = [false, true].map(|keys| {
         explain_split(keys).map_or(0.0, |split| 14.0 + explain_button::width(ui, &split, look))
     });
     let room = right - left;
-    let needs = |shape: usize, keys: bool, note: bool, title: bool| {
-        let buttons: f32 =
-            run_widths[usize::from(keys)].iter().sum::<f32>() + explain_widths[usize::from(keys)];
+    let needs = |(shape, keys, note, title, explains): (usize, bool, bool, bool, bool)| {
+        let explains = if explains {
+            explain_widths[usize::from(keys)]
+        } else {
+            0.0
+        };
+        let buttons: f32 = run_widths[usize::from(keys)].iter().sum::<f32>() + explains;
         let title = if title { title_width + 14.0 } else { 0.0 };
         let note = if note { note_width + dot } else { 0.0 };
         title + note + menu_sizes[shape].iter().sum::<f32>() + dot + 14.0 + buttons + 14.0
     };
+    // The Explain button goes last before the menus would: its key
+    // explains too.
     let fit = [
-        (0, true, true, true),
-        (0, false, true, true),
-        (0, false, false, true),
-        (0, false, false, false),
-        (1, false, false, false),
+        (0, true, true, true, true),
+        (0, false, true, true, true),
+        (0, false, false, true, true),
+        (0, false, false, false, true),
+        (1, false, false, false, true),
+        (1, false, false, false, false),
     ]
     .into_iter()
-    .find(|(shape, keys, note, title)| needs(*shape, *keys, *note, *title) <= room);
+    .find(|fit| needs(*fit) <= room);
     let keys = fit.is_some_and(|(_, keys, ..)| keys);
+    let explains = fit.is_none_or(|(.., explains)| explains);
     // The run buttons' places, from the right; they are made after the
     // menus, so the Tab key and screen readers meet the bar from left to
     // right.
     let mut x = right;
-    let explain_place = explain_split(keys).map(|split| {
+    let explain_place = explain_split(keys).filter(|_| explains).map(|split| {
         let width = explain_widths[usize::from(keys)] - 14.0;
         let place = Rect::from_min_size(pos2(x - width, center - 13.0), vec2(width, 26.0));
         x -= width + 14.0;
@@ -1161,7 +1201,7 @@ fn terminal_toolbar(ui: &mut Ui, rect: Rect, bar: &Bar<'_>, actions: &mut Vec<Ac
         *place = Rect::from_min_size(pos2(x - width, center - 13.0), vec2(width, 26.0));
         x -= width + 14.0;
     }
-    if let Some((shape, _, noted, title)) = fit {
+    if let Some((shape, _, noted, title, _)) = fit {
         let dot_text = || Text::one(look, role, " · ", palette.dim);
         let mut x = left;
         if title {
```

- [ ] **Step 4: Run them to see them pass**

Run: `~/.cargo/bin/cargo test --locked --lib explain && ~/.cargo/bin/cargo test --locked -p tabletist-core --lib explain`
Expected: `test result: ok. 29 passed`, then `test result: ok. 5 passed`. Then `~/.cargo/bin/cargo test --locked --lib -- ui::tests:: ui::sql_results::` passes.

- [ ] **Step 5: The words**

Run `assets/i18n/update.sh`, fill the two new messages as below, then run `assets/i18n/update.sh --check`. Expected: `2926 translated messages.` for each catalog.

```diff
--- a/assets/i18n/ru.po
+++ b/assets/i18n/ru.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-19 10:22-0500\n"
+"POT-Creation-Date: 2026-12-19 23:27-0500\n"
 "PO-Revision-Date: 2026-11-17 22:38-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -2819,6 +2819,10 @@ msgstr ""
 "Ему доступны подключения, которые вы разрешили агентам. «Просмотреть» "
 "покажет, что он делает."
 
+#: src/app.rs
+msgid "SQLite has no Explain analyze"
+msgstr "В SQLite нет Explain analyze"
+
 #: src/app.rs
 #, rust-format
 msgid "That's {rows} rows. Export to a file?"
@@ -6801,10 +6805,6 @@ msgstr "Только оценки. Ничего не выполняется."
 msgid "Explain mode"
 msgstr "Режим Explain"
 
-#: src/ui/explain_button.rs
-msgid "Explain the statement at the cursor"
-msgstr "Выполнить Explain для запроса под курсором"
-
 #: src/ui/explain_button.rs
 msgid "Runs it, measures time and rows, rolls it back."
 msgstr "Выполняет запрос, измеряет время и строки, затем откатывает его."
@@ -12495,6 +12495,10 @@ msgstr ""
 msgid "Explain analyze · {took} · rolled back"
 msgstr "Explain analyze · {took} · откачено"
 
+#: src/ui/sql_editor.rs
+msgid "Explain the statement at the cursor"
+msgstr "Выполнить Explain для запроса под курсором"
+
 #: src/ui/sql_editor.rs
 #, rust-format
 msgid "Explain · {took}"
@@ -12546,6 +12550,11 @@ msgstr "Выполнить"
 msgid "Runs are rolled back. Nothing is changed."
 msgstr "Запуски откатываются. Ничего не меняется."
 
+#. Translators: the hover text of SQLite's Explain button.
+#: src/ui/sql_editor.rs
+msgid "SQLite's query plan: nothing runs"
+msgstr "План запроса SQLite: ничего не выполняется"
+
 #: src/ui/sql_editor.rs
 msgid "This connection opens read-only."
 msgstr "Это подключение открывается только для чтения."
```

```diff
--- a/assets/i18n/pt-BR.po
+++ b/assets/i18n/pt-BR.po
@@ -7,7 +7,7 @@ msgid ""
 msgstr ""
 "Project-Id-Version: Tabletist\n"
 "Report-Msgid-Bugs-To: https://github.com/igor-alexandrov/tabletist/issues\n"
-"POT-Creation-Date: 2026-12-19 10:22-0500\n"
+"POT-Creation-Date: 2026-12-19 23:27-0500\n"
 "PO-Revision-Date: 2026-11-19 16:11-0500\n"
 "Last-Translator: Automatically generated\n"
 "Language-Team: none\n"
@@ -2825,6 +2825,10 @@ msgstr ""
 "Ele pode usar as conexões que você libera para agentes. Revisar mostra o que "
 "ele faz."
 
+#: src/app.rs
+msgid "SQLite has no Explain analyze"
+msgstr "O SQLite não tem Explain analyze"
+
 #: src/app.rs
 #, rust-format
 msgid "That's {rows} rows. Export to a file?"
@@ -6749,10 +6753,6 @@ msgstr "Somente estimativas. Nada é executado."
 msgid "Explain mode"
 msgstr "Modo Explain"
 
-#: src/ui/explain_button.rs
-msgid "Explain the statement at the cursor"
-msgstr "Executar Explain na instrução sob o cursor"
-
 #: src/ui/explain_button.rs
 msgid "Runs it, measures time and rows, rolls it back."
 msgstr "Executa a instrução, mede o tempo e as linhas e a desfaz com rollback."
@@ -12347,6 +12347,10 @@ msgstr ""
 msgid "Explain analyze · {took} · rolled back"
 msgstr "Explain analyze · {took} · rollback feito"
 
+#: src/ui/sql_editor.rs
+msgid "Explain the statement at the cursor"
+msgstr "Executar Explain na instrução sob o cursor"
+
 #: src/ui/sql_editor.rs
 #, rust-format
 msgid "Explain · {took}"
@@ -12400,6 +12404,11 @@ msgstr "Executar"
 msgid "Runs are rolled back. Nothing is changed."
 msgstr "As execuções são desfeitas com rollback. Nada é alterado."
 
+#. Translators: the hover text of SQLite's Explain button.
+#: src/ui/sql_editor.rs
+msgid "SQLite's query plan: nothing runs"
+msgstr "O plano de consulta do SQLite: nada é executado"
+
 #: src/ui/sql_editor.rs
 msgid "This connection opens read-only."
 msgstr "Esta conexão abre em modo somente leitura."
```

```diff
--- a/docs/src/content/docs/sql-editor.md
+++ b/docs/src/content/docs/sql-editor.md
@@ -117,7 +117,9 @@ The operation that takes the most is marked in red with its share ("92% of time"
 
 Text plans and `FORMAT JSON` plans both show as a tree. A text plan longer than the row limit shows as rows, with a note; where **Show all** is offered (a run that only read), it reads the plan as a tree.
 
-Run an `EXPLAIN QUERY PLAN` on SQLite and Results shows its steps as a tree, each under the step it belongs to, in SQLite's own words: `SCAN` reads a whole table and `SEARCH` reads part of it through an index. SQLite's plan has no costs, rows or times, so nothing is marked, nothing starts folded, and a step has no details to open. **Raw** shows the plan as SQLite's shell draws it, and **Copy plan** copies that text. SQLite's plain `EXPLAIN`, its program, shows as rows.
+On a SQLite connection the **Explain** button has one mode, and no ▾: it asks SQLite for its query plan (`EXPLAIN QUERY PLAN`), which runs nothing. :look[Cmd/Ctrl+E (`ctrl+e` in the Omarchy look) explains; SQLite has no Explain analyze, so Cmd+Option+E (Ctrl+Alt+E) only says so, and in the Omarchy look `ctrl+shift+e` opens no menu.]{all}:look[:key[Cmd+E] explains. SQLite has no Explain analyze, so :key[Cmd+Alt+E] only says so.]{mac}:look[:key[Ctrl+E] explains. SQLite has no Explain analyze, so :key[Ctrl+Alt+E] only says so.]{win linux}:look[`ctrl+e` explains. There is no menu, so `ctrl+shift+e` does nothing.]{omarchy}
+
+Run an `EXPLAIN QUERY PLAN` on SQLite, from the button or typed, and Results shows its steps as a tree, each under the step it belongs to, in SQLite's own words: `SCAN` reads a whole table and `SEARCH` reads part of it through an index. SQLite's plan has no costs, rows or times, so nothing is marked, nothing starts folded, and a step has no details to open. **Raw** shows the plan as SQLite's shell draws it, and **Copy plan** copies that text. SQLite's plain `EXPLAIN`, its program, shows as rows.
 
 Only PostgreSQL and SQLite results are read as plans.
```

- [ ] **Step 6: The whole check**

```bash
~/.cargo/bin/cargo fmt --all --check
~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS='-D warnings' ~/.cargo/bin/cargo doc --locked --workspace --no-deps
~/.cargo/bin/cargo test --locked --workspace --all-targets --no-fail-fast
(cd docs && npm ci && npm run check)
```
Expected: all clean. On this machine `tests/redis.rs` `a_connection_probes_the_server_and_names_itself` fails because the local server is Valkey; it fails on main too.

- [ ] **Step 7: Look at it**

A throwaway `both(...)` scene in `src/shots.rs`, never committed, that shows a fake SQLite editor's toolbar. Compare it by eye with `MacPlanSqlite` and `OmarchyPlanSqlite`: "Explain ⌘E" with no ▾. Take the scene out before committing.

- [ ] **Step 8: Commit**

```bash
git add crates/tabletist-core/src/model.rs src/app.rs src/ui assets/i18n docs/src/content/docs/sql-editor.md
git commit -m "Give SQLite the Explain button, with one mode"
```

## Hand test on the SQLite Bookshop (for the PR)

Make the file once: `sqlite3 bookshop.sqlite < crates/tabletist-db/fixtures/bookshop/sqlite.sql`, and add it as a SQLite connection. Then do the following in each look (macOS, Omarchy).

1. The SQL editor's toolbar has **Explain ⌘E** (`explain ctrl+e`) with no ▾. Its hover text says "SQLite's query plan: nothing runs".
2. Put the caret in the covers-by-publisher query from step 1's hand test and press Explain (⌘E, `ctrl+e`). Results shows the nine steps, and the bar reads "Explain · statement at line N · time".
3. ⌥⌘E sends nothing, and the status line says "SQLite has no Explain analyze". In Omarchy, `ctrl+shift+e` opens nothing.
4. On a PostgreSQL connection, after picking Explain analyze in its menu, the SQLite editor's face still reads Explain. The PostgreSQL button keeps its ▾, its two modes and its menu.
5. On a statement that is already `EXPLAIN QUERY PLAN …`, the button says to run it with Run.
