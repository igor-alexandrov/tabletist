# Copy one part of a JSON value, or its path (#370), run 1: the row menu

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A right-click on a line of the row panel's JSON tree opens a menu with **Copy value** (that part of the stored value) and **Copy path** (an expression that reads it, for the connection's engine), in both looks.

**Architecture:**
- **The core** (`crates/tabletist-core/src/json_part.rs`, new): pure functions over the document's own text. `value(source, place)` gives the part at a place (indices down the document) as Copy value says; `path(source, place, engine, column, kind)` writes the expression; `Engine::of(driver, server_version)` tells MariaDB from MySQL. Parts are found with `serde_json`'s `RawValue`, so an object or an array comes back as the stored text, and a repeated key by its place.
- **The tree** (`src/ui/json_view.rs`, `src/ui/menu.rs`): `Doc` keeps its source text. `show` takes a `Field` (the shown name, the column's own name, its `ValueKind`, the `Engine`). `View` keeps the place of the node it draws; each line's label opens a menu with the two items (Copy value alone on the root) through a new `menu::context_id`, whose pop-up id names the node and not only the line's place, so a menu never passes to the next row's document. The line is tinted while that node's menu is open (last frame's node, kept in the tree's memory, so both lines of an object are tinted). A pick copies (`ctx.copy_text`), says it (`toast::say`) and closes the menu, also when the pick was made by a key or a screen reader.
- **The panel** (`src/ui/row_panel.rs`): `FieldSkin` carries the `Engine`, from the workspace's `driver` and `server_version`, and `value_of` builds the `Field`.

**Tech Stack:** Rust, egui (headless tests through `src/testing.rs`), serde_json `RawValue`, gettext catalogs (`assets/i18n`).

**Base:** `5e4c557b` on branch `claude/github-issue-370-bfcf97`: `main` at `a7ffa33c` plus the spec, `docs/superpowers/specs/2026-11-28-json-copy-part-design.md`.

---

## What was decided

On 2026-11-28 Igor picked these, the recommended option each time:

| Question | Decision |
| --- | --- |
| What Copy path gives | **An expression with the column**, ready to paste into a query: PostgreSQL and DuckDB `image_data->'metadata'->>'filename'`, MySQL and SQLite `image_data->>'$.metadata.filename'`, MariaDB and BigQuery `JSON_VALUE(image_data, '$.metadata.filename')`. An object or an array ends in `->` (JSON), not `->>` (text). |
| What Copy value gives for an object or an array | **The part as the database wrote it**: its exact text in the stored value, key order and spacing kept. |
| How #370 ships | **Two runs, a PR each.** This plan is run 1, the right-click menu in both looks and for every engine. Run 2 is the keyboard: lines that take focus, keys that copy, a key that opens the menu. |

Then Igor approved the design as presented ("Looks right"): the root offers Copy value alone, the line stays tinted while its menu is open, the value comes from the stored text, the toast names the node by its path, MariaDB is told from the server version, and a PostgreSQL text column is cast to `jsonb`.

Canvas (version 231): **"macOS – Copy part of a JSON value (#370)"** (`MacJsonCopy`) and **"Omarchy – Copy part of a JSON value (#370)"** (`OmarchyJsonCopy`), on the Table and editing page. They draw:
- the menu on a value's line and on an object's line, with the line tinted;
- the root's menu with Copy value alone;
- the two toasts, and the Omarchy status line;
- the Copy path table by engine;
- a dark crop (macOS).

### Where this plan departs from the spec or the canvas

| The spec | Built | Why |
| --- | --- | --- |
| DuckDB writes PostgreSQL's arrows: `image_data->'metadata'->>'filename'` | DuckDB writes a JSON Pointer: `image_data->>'/metadata/filename'`, `image_data->'/metadata'`, an item `/tags/1`, a key's `~` as `~0` and `/` as `~1` | **Yes** (Igor, 2026-11-28). Run on DuckDB 2.0.0 by the review: DuckDB reads a string after `->` as a path of its own where it can (a key `$x` fails, `$` and the empty key read the whole document, `/x` reads NULL, `\` fails), and its `$` path reads neither the empty key nor an escaped line break or tab. The pointer read all 23 keys tried, at a value and at an object. The canvas now draws DuckDB in a row of its own. |
| A key that is not a plain word is quoted with its `"` and `\` escaped | It is written as JSON writes a string (`$."a\nb"`) | MySQL 8.4 refuses a raw line break or tab in a quoted key ("Invalid JSON path expression"); MariaDB and SQLite read the escapes too (run by the review on MySQL 8.4.11, MariaDB 11.4.13 and SQLite 3.54). |
| A new `src/ui/json_copy.rs` | `crates/tabletist-core/src/json_part.rs`, re-exported as `crate::json_part` | AGENTS.md: a module goes in the core unless it draws, sets up egui or drives the app. This one only reads text. |
| A key in an arrow chain is `'it''s'`; a `$` path's `'` doubled | Each engine's own string literal (`Dialect::value_literal`): `'it''s'` on PostgreSQL, SQLite and DuckDB; MySQL doubles a backslash as well; BigQuery writes `\'`; PostgreSQL writes `E'…'` for a key with a backslash | MySQL and BigQuery read a backslash as an escape in a string, and BigQuery has no doubled quote. The literal the app writes everywhere else is the one that reads back as the key. |
| "The app's `serde_json` dependency names `raw_value`" | Nothing changes in `Cargo.toml` | The module is in the core, whose `serde_json` already names it. |
| `View` carries steps with their keys; `value(source, steps)` and `path(engine, column, text_column, steps, container)`; `show` takes the dialect, the MariaDB flag and the column's kind | `View` carries indices only (its `place`). `value(source, place)` and `path(source, place, engine, column, kind)` walk the stored text for the keys and for whether the part is an object or an array. `show` takes a `Field` (name, column, kind, engine) | The tree's keys are cut and their hidden characters written out, so the keys come from the stored text. A `Field` keeps `show` within clippy's argument count. |
| The line "keeps its hover tint" while its menu is open | The tree has no hover tint of its own: the line takes the hover colour (`surface_hover`) only while its node's menu is open | As the canvas draws it. |
| The terminal look's tint is `accent_soft` | `palette.selection` | The palette has no `accent_soft`. `selection` is the terminal look's accent-tinted row, as the canvas draws it (`--accent-soft`). |
| Both lines of an object are tinted while its menu is open | The line that was clicked is tinted in the frame the menu opens; the other line of its object in the next frame, which the tree asks for | A line is drawn before the tree knows whether a later line's menu is open. |

## Before Task 1

Igor said yes to the DuckDB row above on 2026-11-28, so the plan runs as written: DuckDB writes a JSON Pointer.

## Files

- `crates/tabletist-core/src/json_part.rs` (new), `crates/tabletist-core/src/lib.rs`, `src/lib.rs`: Task 1.
- `src/ui/json_view.rs`, `src/ui/menu.rs`, `src/ui/row_panel.rs`, `src/ui/mod.rs` (the headless tests), `assets/i18n/*`: Task 2.
- `docs/_guide/browsing-data.md`: Task 3.

The commands below run from the worktree root with `~/.cargo/bin/cargo` (the mise shim fails here). The full check is:

```bash
~/.cargo/bin/cargo fmt --all --check
~/.cargo/bin/cargo clippy --locked --workspace --all-targets -- -D warnings
TABLETIST_TEST_PG_URL=postgres://tabletist:tabletist@localhost:55432/tabletist TABLETIST_TEST_MYSQL_URL=mysql://tabletist:tabletist@localhost:53306/tabletist ~/.cargo/bin/cargo test --locked --workspace --all-targets --no-fail-fast
RUSTDOCFLAGS='-D warnings' ~/.cargo/bin/cargo doc --locked --workspace --no-deps
assets/i18n/update.sh --check
```

---

### Task 1: The core finds a part of a document, and writes its path

**Files:** Create `crates/tabletist-core/src/json_part.rs`. Modify `crates/tabletist-core/src/lib.rs`, `src/lib.rs`.

- [ ] **Step 1: Write the failing tests**

A new module holding only its tests for now, declared in the core and re-exported by the app. They cover:
- a nested string without its quotes, numbers as written, `true` and `null`, an array's item;
- an object and an array as their exact text, and the whole document without the space round it;
- a string past 5,000 characters whole, its escapes undone and a hidden character kept;
- a key named twice, found by its place;
- nothing found past the document, and no path for the whole document;
- every engine's path for a value and for an object, an array item, keys that need quoting (a space, a quote, a line break; DuckDB's `$x`, the empty key, `/` and `~`), a column that does, the PostgreSQL text cast, and MariaDB told from MySQL.

````diff
diff --git a/crates/tabletist-core/src/json_part.rs b/crates/tabletist-core/src/json_part.rs
new file mode 100644
--- /dev/null
+++ b/crates/tabletist-core/src/json_part.rs
@@ -0,0 +1,298 @@
+//! One part of a JSON document, found by its place in it: its value as the
+//! document writes it, and the expression that reads it from its column.
+//! The row panel's tree copies them (`ui::json_view`, Copy value and Copy
+//! path).
+//!
+//! A place is a list of indices, never of keys: the third member, then its
+//! second item. A `json` value may name a key twice, and its place tells
+//! the two apart. Both read the document's own text, not the tree's copy of
+//! it, which cuts long strings and writes hidden characters out.
+
+#[cfg(test)]
+mod tests {
+    use super::*;
+
+    /// A book cover's `image_data`, as the database stores it.
+    const COVER: &str = r#"{"id": "a/b.jpg", "metadata": {"size": 6024, "ratio": 1.50, "big": 1e300, "tags": ["blue", "gold"], "filename": "print-cover.jpg", "cover art": true, "it's": null}}"#;
+
+    #[test]
+    fn a_value_is_copied_as_its_text() {
+        // A nested string, without its quotes.
+        assert_eq!(value(COVER, &[1, 4]).as_deref(), Some("print-cover.jpg"));
+        // Numbers as the document writes them, not as a float prints.
+        assert_eq!(value(COVER, &[1, 0]).as_deref(), Some("6024"));
+        assert_eq!(value(COVER, &[1, 1]).as_deref(), Some("1.50"));
+        assert_eq!(value(COVER, &[1, 2]).as_deref(), Some("1e300"));
+        assert_eq!(value(COVER, &[1, 5]).as_deref(), Some("true"));
+        assert_eq!(value(COVER, &[1, 6]).as_deref(), Some("null"));
+        // An item of an array.
+        assert_eq!(value(COVER, &[1, 3, 1]).as_deref(), Some("gold"));
+    }
+
+    #[test]
+    fn an_object_or_an_array_is_copied_as_the_document_writes_it() {
+        assert_eq!(
+            value(COVER, &[1, 3]).as_deref(),
+            Some(r#"["blue", "gold"]"#)
+        );
+        let metadata = value(COVER, &[1]).unwrap();
+        assert!(metadata.starts_with(r#"{"size": 6024, "ratio": 1.50,"#));
+        assert!(metadata.ends_with(r#""it's": null}"#));
+        // The whole document, with what is round it left off.
+        assert_eq!(value(" [1, 2] \n", &[]).as_deref(), Some("[1, 2]"));
+    }
+
+    #[test]
+    fn a_string_is_copied_whole_with_its_escapes_undone() {
+        // 5,000 characters, past the 2,000 the tree shows.
+        let long = "x".repeat(5_000);
+        let source = format!(r#"{{"note": "{long}"}}"#);
+        assert_eq!(value(&source, &[0]), Some(long));
+        // Escapes undone, and a hidden character (the document's `\u202E`)
+        // as it is, not written out as the tree writes it.
+        let source = r#"{"a": "line\none \"quoted\" \u202Eend"}"#;
+        assert_eq!(
+            value(source, &[0]).as_deref(),
+            Some("line\none \"quoted\" \u{202E}end")
+        );
+    }
+
+    #[test]
+    fn a_key_named_twice_is_found_by_its_place() {
+        let source = r#"{"a": 1, "a": 2}"#;
+        assert_eq!(value(source, &[0]).as_deref(), Some("1"));
+        assert_eq!(value(source, &[1]).as_deref(), Some("2"));
+        // A path names the key, and cannot: SQLite reads the first of the
+        // two, PostgreSQL's json the last. A known limit.
+        assert_eq!(
+            path(source, &[1], Engine::Sqlite, "meta", ValueKind::Json).as_deref(),
+            Some("meta->>'$.a'")
+        );
+    }
+
+    #[test]
+    fn nothing_is_found_past_the_document() {
+        assert_eq!(value(COVER, &[9]), None);
+        assert_eq!(value(COVER, &[0, 0]), None, "a string has no parts");
+        assert_eq!(value("not json", &[]), None);
+        assert_eq!(
+            path(COVER, &[9], Engine::Postgres, "image_data", ValueKind::Json),
+            None
+        );
+    }
+
+    #[test]
+    fn the_whole_document_has_no_path() {
+        assert_eq!(
+            path(COVER, &[], Engine::Postgres, "image_data", ValueKind::Json),
+            None
+        );
+    }
+
+    /// The path of the part at `place` of COVER in `image_data`, a JSON
+    /// column, on `engine`.
+    fn cover(engine: Engine, place: &[usize]) -> String {
+        path(COVER, place, engine, "image_data", ValueKind::Json).unwrap()
+    }
+
+    #[test]
+    fn each_engine_writes_a_value_s_path_as_text() {
+        let place = [1, 4];
+        assert_eq!(
+            cover(Engine::Postgres, &place),
+            "image_data->'metadata'->>'filename'"
+        );
+        assert_eq!(
+            cover(Engine::DuckDb, &place),
+            "image_data->>'/metadata/filename'"
+        );
+        assert_eq!(
+            cover(Engine::MySql, &place),
+            "image_data->>'$.metadata.filename'"
+        );
+        assert_eq!(
+            cover(Engine::Sqlite, &place),
+            "image_data->>'$.metadata.filename'"
+        );
+        assert_eq!(
+            cover(Engine::MariaDb, &place),
+            "JSON_VALUE(image_data, '$.metadata.filename')"
+        );
+        assert_eq!(
+            cover(Engine::BigQuery, &place),
+            "JSON_VALUE(image_data, '$.metadata.filename')"
+        );
+    }
+
+    #[test]
+    fn each_engine_writes_an_object_s_path_as_json() {
+        let place = [1];
+        assert_eq!(cover(Engine::Postgres, &place), "image_data->'metadata'");
+        assert_eq!(cover(Engine::DuckDb, &place), "image_data->'/metadata'");
+        assert_eq!(cover(Engine::MySql, &place), "image_data->'$.metadata'");
+        assert_eq!(cover(Engine::Sqlite, &place), "image_data->'$.metadata'");
+        assert_eq!(
+            cover(Engine::MariaDb, &place),
+            "JSON_QUERY(image_data, '$.metadata')"
+        );
+        assert_eq!(
+            cover(Engine::BigQuery, &place),
+            "JSON_QUERY(image_data, '$.metadata')"
+        );
+        // An array is a document too.
+        assert_eq!(
+            cover(Engine::Postgres, &[1, 3]),
+            "image_data->'metadata'->'tags'"
+        );
+    }
+
+    #[test]
+    fn an_item_is_an_index() {
+        let place = [1, 3, 1];
+        assert_eq!(
+            cover(Engine::Postgres, &place),
+            "image_data->'metadata'->'tags'->>1"
+        );
+        assert_eq!(
+            cover(Engine::MySql, &place),
+            "image_data->>'$.metadata.tags[1]'"
+        );
+        assert_eq!(
+            cover(Engine::BigQuery, &place),
+            "JSON_VALUE(image_data, '$.metadata.tags[1]')"
+        );
+        assert_eq!(
+            cover(Engine::DuckDb, &place),
+            "image_data->>'/metadata/tags/1'"
+        );
+        // A document that is an array.
+        assert_eq!(
+            path(
+                "[[1, 2]]",
+                &[0, 1],
+                Engine::Sqlite,
+                "pairs",
+                ValueKind::Json
+            )
+            .as_deref(),
+            Some("pairs->>'$[0][1]'")
+        );
+    }
+
+    #[test]
+    fn a_key_that_is_no_plain_word_is_quoted() {
+        // A space: quoted in a JSON path, a string as any key is in the
+        // arrows.
+        assert_eq!(
+            cover(Engine::Postgres, &[1, 5]),
+            "image_data->'metadata'->>'cover art'"
+        );
+        assert_eq!(
+            cover(Engine::MySql, &[1, 5]),
+            r#"image_data->>'$.metadata."cover art"'"#
+        );
+        // A quote: each engine's string writes it its own way.
+        assert_eq!(
+            cover(Engine::Postgres, &[1, 6]),
+            "image_data->'metadata'->>'it''s'"
+        );
+        assert_eq!(
+            cover(Engine::Sqlite, &[1, 6]),
+            r#"image_data->>'$.metadata."it''s"'"#
+        );
+        assert_eq!(
+            cover(Engine::BigQuery, &[1, 6]),
+            r#"JSON_VALUE(image_data, '$.metadata."it\'s"')"#
+        );
+        // A double quote and a backslash are escaped in the JSON path, and
+        // MySQL's string doubles the backslashes.
+        let source = r#"{"a\"b\\c": 1}"#;
+        assert_eq!(
+            path(source, &[0], Engine::Sqlite, "meta", ValueKind::Json).as_deref(),
+            Some(r#"meta->>'$."a\"b\\c"'"#)
+        );
+        assert_eq!(
+            path(source, &[0], Engine::MySql, "meta", ValueKind::Json).as_deref(),
+            Some(r#"meta->>'$."a\\"b\\\\c"'"#)
+        );
+        // A line break or a tab is written as JSON writes it: MySQL reads
+        // the escape in a path, and refuses the raw character.
+        let source = r#"{"a\nb\tc": 1}"#;
+        assert_eq!(
+            path(source, &[0], Engine::Sqlite, "meta", ValueKind::Json).as_deref(),
+            Some(r#"meta->>'$."a\nb\tc"'"#)
+        );
+        assert_eq!(
+            path(source, &[0], Engine::MySql, "meta", ValueKind::Json).as_deref(),
+            Some(r#"meta->>'$."a\\nb\\tc"'"#)
+        );
+        // DuckDB's JSON Pointer reads every key: those its arrows would take
+        // for paths of their own, the empty key, a line break; `~` and `/`
+        // escaped.
+        for (source, want) in [
+            (r#"{"$x": 1}"#, "meta->>'/$x'"),
+            (r#"{"": 1}"#, "meta->>'/'"),
+            (r#"{"a\nb": 1}"#, "meta->>'/a\nb'"),
+            (r#"{"a/b~c": 1}"#, "meta->>'/a~1b~0c'"),
+            (r#"{"it's": 1}"#, "meta->>'/it''s'"),
+        ] {
+            assert_eq!(
+                path(source, &[0], Engine::DuckDb, "meta", ValueKind::Json).as_deref(),
+                Some(want),
+                "{source}"
+            );
+        }
+        // A digit first is no plain word either.
+        assert_eq!(
+            path(
+                r#"{"2024": 1}"#,
+                &[0],
+                Engine::Sqlite,
+                "meta",
+                ValueKind::Json
+            )
+            .as_deref(),
+            Some(r#"meta->>'$."2024"'"#)
+        );
+    }
+
+    #[test]
+    fn a_column_is_quoted_where_it_must_be() {
+        let source = r#"{"a": 1}"#;
+        let on = |engine, column| path(source, &[0], engine, column, ValueKind::Json).unwrap();
+        assert_eq!(on(Engine::Postgres, "Image Data"), r#""Image Data"->>'a'"#);
+        assert_eq!(on(Engine::MySql, "order"), "`order`->>'$.a'");
+        assert_eq!(
+            on(Engine::BigQuery, "my col"),
+            "JSON_VALUE(`my col`, '$.a')"
+        );
+    }
+
+    #[test]
+    fn a_text_column_is_cast_on_postgres_alone() {
+        let source = r#"{"tags": ["a"]}"#;
+        let on = |engine| path(source, &[0, 0], engine, "notes", ValueKind::Text).unwrap();
+        assert_eq!(on(Engine::Postgres), "notes::jsonb->'tags'->>0");
+        assert_eq!(on(Engine::DuckDb), "notes->>'/tags/0'");
+        assert_eq!(on(Engine::MySql), "notes->>'$.tags[0]'");
+    }
+
+    #[test]
+    fn mariadb_is_told_from_mysql_by_its_version() {
+        assert_eq!(
+            Engine::of(Driver::MySql, Some("MariaDB 11.4.2")),
+            Engine::MariaDb
+        );
+        assert_eq!(
+            Engine::of(Driver::MySql, Some("MySQL 8.4.3")),
+            Engine::MySql
+        );
+        // Not known yet: MySQL.
+        assert_eq!(Engine::of(Driver::MySql, None), Engine::MySql);
+        assert_eq!(
+            Engine::of(Driver::Postgres, Some("PostgreSQL 17.2")),
+            Engine::Postgres
+        );
+        assert_eq!(Engine::of(Driver::Files, None), Engine::DuckDb);
+    }
+}
diff --git a/crates/tabletist-core/src/lib.rs b/crates/tabletist-core/src/lib.rs
--- a/crates/tabletist-core/src/lib.rs
+++ b/crates/tabletist-core/src/lib.rs
@@ -23,6 +23,7 @@
 pub mod history;
 pub mod i18n;
 pub mod json;
+pub mod json_part;
 pub mod key_picker;
 pub mod keymap;
 pub mod known_hosts;
diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -23,7 +23,7 @@
 pub use tabletist_core::fixtures;
 pub use tabletist_core::{
     agents_shown, backend, clock, completion, connections, dates, desktop_theme, edit, endpoint,
-    env, export, export_sheet, font_files, format, history, i18n, json, key_picker, keymap,
-    known_hosts, labels, managed, model, paths, recents, relay, review, search, secrets, selection,
-    session, settings, source_names, theme, update, util, vim, zones,
+    env, export, export_sheet, font_files, format, history, i18n, json, json_part, key_picker,
+    keymap, known_hosts, labels, managed, model, paths, recents, relay, review, search, secrets,
+    selection, session, settings, source_names, theme, update, util, vim, zones,
 };
````

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-core --lib json_part`

Expected: they don't compile yet, for want of `value`, `path` and `Engine`:

```text
error[E0425]: cannot find function `value` in this scope
error[E0425]: cannot find type `Engine` in this scope
error[E0433]: cannot find type `Engine` in this scope
error[E0433]: cannot find type `ValueKind` in this scope
error[E0423]: expected function, found built-in attribute `path`
error[E0433]: cannot find type `Driver` in this scope
error: could not compile `tabletist-core` (lib test) due to 97 previous errors; 1 warning emitted
```

- [ ] **Step 3: Find the part, and write its path**

Above the tests:

````diff
diff --git a/crates/tabletist-core/src/json_part.rs b/crates/tabletist-core/src/json_part.rs
--- a/crates/tabletist-core/src/json_part.rs
+++ b/crates/tabletist-core/src/json_part.rs
@@ -7,6 +7,241 @@
 //! second item. A `json` value may name a key twice, and its place tells
 //! the two apart. Both read the document's own text, not the tree's copy of
 //! it, which cuts long strings and writes hidden characters out.
+
+use std::fmt::Write as _;
+
+use serde::de::{Deserializer, MapAccess, Visitor};
+use serde_json::value::RawValue;
+use tabletist_db::{Dialect, Driver, Value, ValueKind};
+
+/// The engine a path is written for: a connection's dialect, with MariaDB
+/// apart from MySQL, as it has neither JSON arrow.
+#[derive(Debug, Clone, Copy, PartialEq, Eq)]
+pub enum Engine {
+    Postgres,
+    MySql,
+    MariaDb,
+    Sqlite,
+    BigQuery,
+    DuckDb,
+}
+
+impl Engine {
+    /// The engine of a session on `driver` whose server named itself
+    /// `version` (`MariaDB 11.4.2`), where that is known yet. Until it is,
+    /// a MySQL session is taken for MySQL.
+    pub fn of(driver: Driver, version: Option<&str>) -> Self {
+        match driver {
+            Driver::Postgres => Self::Postgres,
+            Driver::MySql if version.is_some_and(|version| version.starts_with("MariaDB")) => {
+                Self::MariaDb
+            }
+            Driver::MySql => Self::MySql,
+            Driver::Sqlite => Self::Sqlite,
+            Driver::BigQuery => Self::BigQuery,
+            Driver::Files => Self::DuckDb,
+        }
+    }
+
+    fn dialect(self) -> Dialect {
+        match self {
+            Self::Postgres => Dialect::Postgres,
+            Self::MySql | Self::MariaDb => Dialect::MySql,
+            Self::Sqlite => Dialect::Sqlite,
+            Self::BigQuery => Dialect::BigQuery,
+            Self::DuckDb => Dialect::DuckDb,
+        }
+    }
+}
+
+/// One step down a document: into a member, by its key, or an item.
+#[derive(Debug, PartialEq)]
+enum Step {
+    Key(String),
+    Item(usize),
+}
+
+/// The value at `place` in `source`, as Copy value gives it: a string's
+/// text, without its quotes and with its escapes undone; anything else as
+/// `source` writes it (a number's digits, `true`, an object with its keys
+/// in their order and its spacing). None where `source` is no JSON or has
+/// nothing at `place`.
+pub fn value(source: &str, place: &[usize]) -> Option<String> {
+    let (_, part) = part(source, place)?;
+    let text = part.get();
+    Some(match text.as_bytes().first() {
+        // A string with a lone surrogate (`"\ud800"`) is no Rust string:
+        // it is given as it is written.
+        Some(b'"') => serde_json::from_str(text).unwrap_or_else(|_| text.to_owned()),
+        _ => text.to_owned(),
+    })
+}
+
+/// The expression that reads the part at `place` of the document in the
+/// column `column` (its name as the database has it, of `kind`), on
+/// `engine`: as text for a value, as JSON for an object or an array. None
+/// for the whole document, whose expression is the column, and where
+/// `source` has nothing at `place`.
+pub fn path(
+    source: &str,
+    place: &[usize],
+    engine: Engine,
+    column: &str,
+    kind: ValueKind,
+) -> Option<String> {
+    if place.is_empty() {
+        return None;
+    }
+    let (steps, part) = part(source, place)?;
+    let document = matches!(part.get().as_bytes().first(), Some(b'{' | b'['));
+    let dialect = engine.dialect();
+    let name = dialect.ident(column);
+    let literal = |text: &str| dialect.value_literal(&Value::Text(text.into()), ValueKind::Text);
+    Some(match engine {
+        Engine::Postgres => {
+            let mut out = name.into_owned();
+            // PostgreSQL's arrows read json and jsonb, not text.
+            if kind == ValueKind::Text {
+                out.push_str("::jsonb");
+            }
+            for (at, step) in steps.iter().enumerate() {
+                let arrow = if at + 1 == steps.len() && !document {
+                    "->>"
+                } else {
+                    "->"
+                };
+                match step {
+                    Step::Key(key) => {
+                        let _ = write!(out, "{arrow}{}", literal(key));
+                    }
+                    Step::Item(index) => {
+                        let _ = write!(out, "{arrow}{index}");
+                    }
+                }
+            }
+            out
+        }
+        Engine::MySql | Engine::Sqlite => {
+            let arrow = if document { "->" } else { "->>" };
+            format!("{name}{arrow}{}", literal(&json_path(&steps)))
+        }
+        // DuckDB's arrows take a string as a key only where it reads as no
+        // path of its own (`$x`, `/x` and the empty key do), and its JSON
+        // path reads neither the empty key nor an escaped line break: a
+        // JSON Pointer reads every key.
+        Engine::DuckDb => {
+            let arrow = if document { "->" } else { "->>" };
+            format!("{name}{arrow}{}", literal(&pointer(&steps)))
+        }
+        Engine::MariaDb | Engine::BigQuery => {
+            let function = if document { "JSON_QUERY" } else { "JSON_VALUE" };
+            format!("{function}({name}, {})", literal(&json_path(&steps)))
+        }
+    })
+}
+
+/// `steps` as a JSON path: `$.metadata.tags[0]`, a key that is not a
+/// plain word written as a JSON string (`$."cover art"`, `$."a\nb"`): MySQL
+/// refuses a raw line break or tab in one.
+fn json_path(steps: &[Step]) -> String {
+    let mut path = String::from("$");
+    for step in steps {
+        match step {
+            Step::Key(key) if plain(key) => {
+                path.push('.');
+                path.push_str(key);
+            }
+            Step::Key(key) => {
+                path.push('.');
+                // A string always writes as JSON.
+                path.push_str(&serde_json::to_string(key).unwrap_or_default());
+            }
+            Step::Item(index) => {
+                let _ = write!(path, "[{index}]");
+            }
+        }
+    }
+    path
+}
+
+/// `steps` as a JSON Pointer: `/metadata/tags/0`, a key's `~` written `~0`
+/// and its `/` written `~1`.
+fn pointer(steps: &[Step]) -> String {
+    let mut pointer = String::new();
+    for step in steps {
+        pointer.push('/');
+        match step {
+            Step::Key(key) => pointer.push_str(&key.replace('~', "~0").replace('/', "~1")),
+            Step::Item(index) => {
+                let _ = write!(pointer, "{index}");
+            }
+        }
+    }
+    pointer
+}
+
+/// Whether `key` can stand bare in a JSON path: a letter or `_`, then
+/// letters, digits and `_`.
+fn plain(key: &str) -> bool {
+    let mut characters = key.chars();
+    characters
+        .next()
+        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
+        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
+}
+
+/// The part at `place` in `source`, as its text there, and the steps down
+/// to it.
+fn part<'a>(source: &'a str, place: &[usize]) -> Option<(Vec<Step>, &'a RawValue)> {
+    let mut part: &RawValue = serde_json::from_str(source).ok()?;
+    let mut steps = Vec::with_capacity(place.len());
+    for &index in place {
+        let text = part.get();
+        let (step, inner) = match text.as_bytes().first()? {
+            b'{' => {
+                let Members(members) = serde_json::from_str(text).ok()?;
+                let (key, inner) = members.into_iter().nth(index)?;
+                (Step::Key(key), inner)
+            }
+            b'[' => {
+                let items: Vec<&RawValue> = serde_json::from_str(text).ok()?;
+                (Step::Item(index), *items.get(index)?)
+            }
+            _ => return None,
+        };
+        steps.push(step);
+        part = inner;
+    }
+    Some((steps, part))
+}
+
+/// An object's members in the order its text has them, each value as its
+/// text: serde_json's own map sorts its keys and keeps one of two alike.
+struct Members<'a>(Vec<(String, &'a RawValue)>);
+
+impl<'de> serde::Deserialize<'de> for Members<'de> {
+    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
+        struct Of;
+
+        impl<'de> Visitor<'de> for Of {
+            type Value = Members<'de>;
+
+            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
+                formatter.write_str("a JSON object")
+            }
+
+            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members<'de>, A::Error> {
+                let mut members = Vec::with_capacity(map.size_hint().unwrap_or(0));
+                while let Some(member) = map.next_entry::<String, &'de RawValue>()? {
+                    members.push(member);
+                }
+                Ok(Members(members))
+            }
+        }
+
+        deserializer.deserialize_map(Of)
+    }
+}
 
 #[cfg(test)]
 mod tests {
````

- [ ] **Step 4: Run them to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist-core --lib json_part`

Expected:

```text
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 1169 filtered out; finished in 0.00s
```

- [ ] **Step 5: Run the full check**

Expected: every step passes.

- [ ] **Step 6: Commit**

```bash
git add crates/tabletist-core/src/json_part.rs crates/tabletist-core/src/lib.rs src/lib.rs
git commit -m "Find one part of a JSON document by its place, and write the path that reads it"
```

### Task 2: A line of the tree copies its value or its path

**Files:** Modify `src/ui/json_view.rs`, `src/ui/menu.rs`, `src/ui/row_panel.rs`, `src/ui/mod.rs`, `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`.

- [ ] **Step 1: Write the failing tests**

In every look, on the fake connection (SQLite) with `meta` = `{"plan":"pro","seats":[3,4]}`: a string's line copies `pro` and says "Copied meta.plan"; an item's line copies `meta->>'$.seats[0]'` and says "Copied the path to meta.seats[0]"; an array's first line copies `[3,4]`, its closing line `meta->'$.seats'`; the root's menu has Copy value alone, which copies the whole document. Both lines of `seats` take the tint while its menu is open from its closing line, its items and other lines do not, and Escape takes it away. A pick through the accessibility tree closes the menu, and the next row (Arrow Down) does not keep the last row's menu open.

````diff
diff --git a/src/ui/mod.rs b/src/ui/mod.rs
--- a/src/ui/mod.rs
+++ b/src/ui/mod.rs
@@ -8716,6 +8716,153 @@
         );
     }
 
+    /// A secondary click on the middle of the line of a document that
+    /// reads `line`.
+    fn right_click_line(harness: &mut Harness, line: &str) {
+        let tree = harness.settle();
+        let at = crate::testing::bounds(&tree, line, egui::accesskit::Role::Label)
+            .unwrap_or_else(|| panic!("no line reads {line:?}"))
+            .center();
+        let button = |pressed| egui::Event::PointerButton {
+            pos: at,
+            button: egui::PointerButton::Secondary,
+            pressed,
+            modifiers: Modifiers::NONE,
+        };
+        harness.frame(vec![egui::Event::PointerMoved(at)]);
+        harness.frame(vec![button(true)]);
+        harness.frame(vec![button(false)]);
+        harness.settle();
+    }
+
+    #[test]
+    fn a_line_of_a_document_copies_its_value_or_its_path() {
+        for look in crate::theme::Look::ALL {
+            let mut harness = Harness::new();
+            harness.set_look(look);
+            with_json(&mut harness, r#"{"plan":"pro","seats":[3,4]}"#);
+            let say = |text: &str| look.label(text);
+            let said = |harness: &Harness| crate::ui::toast::said(&harness.ctx);
+            // A value: a string without its quotes.
+            right_click_line(&mut harness, r#""plan": "pro","#);
+            harness.click(&say("Copy value"));
+            assert_eq!(harness.copied.as_deref(), Some("pro"), "{}", look.name);
+            assert_eq!(
+                said(&harness),
+                Some(say("Copied meta.plan")),
+                "{}",
+                look.name
+            );
+            // An item's path, as the fake connection's SQLite reads it.
+            right_click_line(&mut harness, "3,");
+            harness.click(&say("Copy path"));
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some("meta->>'$.seats[0]'"),
+                "{}",
+                look.name
+            );
+            assert_eq!(
+                said(&harness),
+                Some(say("Copied the path to meta.seats[0]")),
+                "{}",
+                look.name
+            );
+            // An array, from its first line: as the document writes it.
+            right_click_line(&mut harness, r#""seats": ["#);
+            harness.click(&say("Copy value"));
+            assert_eq!(harness.copied.as_deref(), Some("[3,4]"), "{}", look.name);
+            // Its closing line is its too, and its path reads JSON.
+            right_click_line(&mut harness, "]");
+            harness.click(&say("Copy path"));
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some("meta->'$.seats'"),
+                "{}",
+                look.name
+            );
+            // The whole document: its path would be the column.
+            right_click_line(&mut harness, "{");
+            assert!(harness.has(&say("Copy value")), "{}", look.name);
+            assert!(!harness.has(&say("Copy path")), "{}", look.name);
+            harness.click(&say("Copy value"));
+            assert_eq!(
+                harness.copied.as_deref(),
+                Some(r#"{"plan":"pro","seats":[3,4]}"#),
+                "{}",
+                look.name
+            );
+        }
+    }
+
+    /// Whether the line of a document that reads `line` is painted over
+    /// the tint a line takes while its node's menu is open.
+    fn line_tinted(harness: &Harness, line: &str) -> bool {
+        let palette = harness.app.palette;
+        let tint = if harness.app.look.terminal {
+            palette.selection
+        } else {
+            palette.surface_hover
+        };
+        let text = harness
+            .painted_rect(line)
+            .unwrap_or_else(|| panic!("nothing painted reads {line:?}"));
+        harness
+            .fills
+            .iter()
+            .any(|(fill, color)| *color == tint && fill.contains(text.center()))
+    }
+
+    #[test]
+    fn a_line_s_node_is_tinted_on_both_its_lines_while_its_menu_is_open() {
+        for look in crate::theme::Look::ALL {
+            let mut harness = Harness::new();
+            harness.set_look(look);
+            with_json(&mut harness, r#"{"plan":"pro","seats":[3,4]}"#);
+            harness.settle();
+            assert!(!line_tinted(&harness, r#""seats": ["#), "{}", look.name);
+            // From its closing line: its first line takes the tint too, and
+            // its items do not.
+            right_click_line(&mut harness, "]");
+            assert!(line_tinted(&harness, "]"), "{}", look.name);
+            assert!(line_tinted(&harness, r#""seats": ["#), "{}", look.name);
+            assert!(!line_tinted(&harness, "3,"), "{}", look.name);
+            assert!(!line_tinted(&harness, r#""plan": "pro","#), "{}", look.name);
+            // Closed, the tint goes.
+            harness.press(Key::Escape, Modifiers::NONE);
+            harness.settle();
+            assert!(!line_tinted(&harness, "]"), "{}", look.name);
+            assert!(!line_tinted(&harness, r#""seats": ["#), "{}", look.name);
+        }
+    }
+
+    #[test]
+    fn a_line_s_menu_closes_on_a_pick_by_a_screen_reader_and_with_its_row() {
+        let mut harness = Harness::new();
+        harness.connect_fake();
+        harness.click("users");
+        let mut page = crate::testing::page(2, false);
+        page.rows[0][2] = tabletist_db::Value::Text(r#"{"plan":"pro"}"#.into());
+        page.rows[1][2] = tabletist_db::Value::Text(r#"{"plan":"max"}"#.into());
+        harness.answer_rows(page);
+        harness.click("Row 1");
+        // A pick through the accessibility tree, as a screen reader or a
+        // key makes it, closes the menu as a click does.
+        right_click_line(&mut harness, r#""plan": "pro""#);
+        harness.click("Copy value");
+        harness.settle();
+        assert_eq!(harness.copied.as_deref(), Some("pro"));
+        assert!(!egui::Popup::is_any_open(&harness.ctx));
+        // The menu is its row's: the next row's document, in the same
+        // place, does not take it over.
+        right_click_line(&mut harness, r#""plan": "pro""#);
+        assert!(egui::Popup::is_any_open(&harness.ctx));
+        harness.press(Key::ArrowDown, Modifiers::NONE);
+        assert!(harness.has(r#""plan": "max""#));
+        assert!(!egui::Popup::is_any_open(&harness.ctx));
+        assert!(!harness.has("Copy value"));
+    }
+
     #[test]
     fn a_fold_toggle_keeps_the_keyboard_after_it_is_pressed() {
         let mut harness = Harness::new();
````

- [ ] **Step 2: Run them to see them fail**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib -- ui::tests::a_line_`

The filter also runs two older tests whose names start `a_line_`; they pass. Expected: the three new tests fail, for want of a menu:

```text
test ui::tests::a_line_s_menu_closes_on_a_pick_by_a_screen_reader_and_with_its_row ... FAILED
test ui::tests::a_line_s_node_is_tinted_on_both_its_lines_while_its_menu_is_open ... FAILED
test ui::tests::a_line_of_a_document_copies_its_value_or_its_path ... FAILED
thread 'ui::tests::a_line_s_menu_closes_on_a_pick_by_a_screen_reader_and_with_its_row' panicked at src/testing.rs:298:32:
nothing labelled "Copy value": […]
thread 'ui::tests::a_line_s_node_is_tinted_on_both_its_lines_while_its_menu_is_open' panicked at src/ui/mod.rs:8827:13:
standard
thread 'ui::tests::a_line_of_a_document_copies_its_value_or_its_path' panicked at src/testing.rs:298:32:
test result: FAILED. 2 passed; 3 failed; 0 ignored; 0 measured; 3185 filtered out; finished in 0.07s
error: test failed, to rerun pass `-p tabletist --lib`
```

- [ ] **Step 3: Give each line its node's menu**

The document keeps its text; `show` takes the `Field`; each line knows its node, opens the menu, is tinted while it is open, and copies:

````diff
diff --git a/src/ui/json_view.rs b/src/ui/json_view.rs
--- a/src/ui/json_view.rs
+++ b/src/ui/json_view.rs
@@ -44,6 +44,9 @@
     root: Json,
     lines: usize,
     containers: usize,
+    /// The text it was parsed from, which a part of it is copied from:
+    /// the tree's strings are cut and their hidden characters written out.
+    source: Box<str>,
 }
 
 pub fn parse(text: &str) -> Option<Doc> {
@@ -53,6 +56,7 @@
         root,
         lines,
         containers,
+        source: text.into(),
     })
 }
 
@@ -296,13 +300,27 @@
     all: Option<bool>,
 }
 
-/// Draws `doc`. `id` identifies the value; `name` (the column) is the root's
-/// accessible name.
+/// The field a document is the value of: what its tree's names start with,
+/// and what a part's path is written from.
+#[derive(Clone, Copy)]
+pub struct Field<'a> {
+    /// Its column's name as the screen shows it: the root's accessible
+    /// name, and the start of every node's.
+    pub name: &'a str,
+    /// Its column's name as the database has it.
+    pub column: &'a str,
+    /// What the column holds: a text column holding JSON is cast to it on
+    /// PostgreSQL.
+    pub kind: ValueKind,
+    pub engine: crate::json_part::Engine,
+}
+
+/// Draws `doc`, the value of `field`. `id` identifies the value.
 pub fn show(
     ui: &mut Ui,
     id: Id,
     doc: &Doc,
-    name: &str,
+    field: Field<'_>,
     locale: Locale,
     palette: &Palette,
     look: &theme::Look,
@@ -310,6 +328,10 @@
     let folding: Folding = ui.data(|data| data.get_temp(id)).unwrap_or_default();
     let role = TextRole::pick(look, TextRole::Json, TextRole::OJson);
     let keys = key_color(look, palette);
+    // The node whose menu was open last frame: its lines keep their tint,
+    // the first line of an object as well as its closing one.
+    let menu = id.with("menu");
+    let menu_was: Option<Id> = ui.data(|data| data.get_temp(menu));
     let mut view = View {
         locale,
         palette,
@@ -320,17 +342,32 @@
         open_all: doc.lines <= OPEN_LINES,
         rows: 0,
         folded: 0,
+        source: &doc.source,
+        field,
+        place: Vec::new(),
+        menu_was,
+        menu_now: None,
     };
     ui.scope(|ui| {
         // The role carries the design's line height.
         ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
         let slot = Slot {
             key: None,
-            name,
+            name: field.name,
             comma: false,
         };
         view.node(ui, 0, slot, &doc.root, id.with(folding.generation));
     });
+    if view.menu_now != menu_was {
+        ui.data_mut(|data| match view.menu_now {
+            Some(node) => {
+                data.insert_temp(menu, node);
+            }
+            None => data.remove::<Id>(menu),
+        });
+        // The lines drawn before the one whose menu opened take its tint.
+        ui.ctx().request_repaint();
+    }
     if view.rows >= MAX_ROWS {
         Text::one(
             look,
@@ -432,6 +469,30 @@
     rows: usize,
     /// Folded objects and arrays drawn, so Expand all has work to do.
     folded: usize,
+    /// The document's text, which a copy reads.
+    source: &'a str,
+    field: Field<'a>,
+    /// Where the node being drawn sits: its index in each object or array
+    /// on the way down to it. Empty for the root.
+    place: Vec<usize>,
+    /// The node whose menu was open last frame, and the one open now.
+    menu_was: Option<Id>,
+    menu_now: Option<Id>,
+}
+
+/// What a line's menu copies.
+#[derive(Clone, Copy)]
+enum Pick {
+    Value,
+    Path,
+}
+
+/// The node a line is of, for its menu: its id, and its name, a path from
+/// the column (`meta.tags[0]`).
+#[derive(Clone, Copy)]
+struct Target<'s> {
+    id: Id,
+    name: &'s str,
 }
 
 /// The colour a member's name is written in: the tree's, and the editor's
@@ -450,6 +511,7 @@
             return;
         }
         let Slot { key, name, comma } = slot;
+        let target = Target { id, name };
         let mut job = self.line();
         if let Some(key) = key {
             self.push(&mut job, key, self.keys);
@@ -486,7 +548,7 @@
                 if comma {
                     self.push(&mut job, ",", self.palette.text);
                 }
-                self.row(ui, depth, None, job);
+                self.row(ui, depth, None, job, target);
                 return;
             }
         };
@@ -508,7 +570,7 @@
             gettext(self.locale, "Expand {name}")
         };
         let toggle = crate::i18n::fill(&verb, &[("{name}", name)]);
-        if self.row(ui, depth, Some((open, &toggle, id)), job) {
+        if self.row(ui, depth, Some((open, &toggle, id)), job, target) {
             ui.data_mut(|data| data.insert_temp(id, !open));
         }
         if !open {
@@ -522,7 +584,9 @@
                         name: &format!("{name}[{index}]"),
                         comma: index + 1 < items.len(),
                     };
+                    self.place.push(index);
                     self.node(ui, depth + 1, slot, item, id.with(index));
+                    self.place.pop();
                 }
             }
             Json::Object(entries) => {
@@ -533,7 +597,9 @@
                         name: &format!("{name}.{}", &key[1..key.len() - 1]),
                         comma: index + 1 < entries.len(),
                     };
+                    self.place.push(index);
                     self.node(ui, depth + 1, slot, item, id.with(index));
+                    self.place.pop();
                 }
             }
             _ => {}
@@ -544,7 +610,8 @@
             if comma {
                 self.push(&mut job, ",", self.palette.text);
             }
-            self.row(ui, depth, None, job);
+            // The closing line is its object's, and opens its menu.
+            self.row(ui, depth, None, job, target);
         }
     }
 
@@ -567,45 +634,132 @@
         }
     }
 
-    /// One line: indent, then `job`; a fold toggle (whether its node is
-    /// open, its accessible name and its node's id) sits in the indent to
-    /// its left, drawn while the pointer is over the line. Returns whether
-    /// the toggle was clicked.
+    /// One line of the node `target`: indent, then `job`; a fold toggle
+    /// (whether its node is open, its accessible name and its node's id)
+    /// sits in the indent to its left, drawn while the pointer is over the
+    /// line. A secondary click opens the node's menu, and the line is
+    /// tinted while it is open. Returns whether the toggle was clicked.
     fn row(
         &mut self,
         ui: &mut Ui,
         depth: usize,
         toggle: Option<(bool, &str, Id)>,
         job: Line,
+        target: Target<'_>,
     ) -> bool {
         self.rows += 1;
         let height = self.role.row_height(ui.ctx(), self.look.faces);
-        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
-            ui.spacing_mut().item_spacing.x = 0.0;
-            // Two characters per level, as the design's `pre` indents.
-            let indent = depth as f32 * self.role.width(ui.ctx(), self.look.faces, "  ");
-            ui.add_space(indent);
-            let left = ui.cursor().left();
-            // Long strings (paths, hashes) break anywhere, as the design
-            // wraps them, not at the last space.
-            let mut text = job.text.unwrap_or_else(|| Text::new(self.look));
-            text.job_mut().wrap.max_width = ui.available_width().max(1.0);
-            text.job_mut().wrap.break_anywhere = true;
-            let laid = text.layout(ui.ctx());
-            let label = ui.add(Label::new(laid.galley).selectable(true));
-            match toggle {
-                Some((open, text, id)) => {
-                    let rect = egui::Rect::from_min_size(
-                        egui::pos2(left - TOGGLE, label.rect.top()),
-                        vec2(TOGGLE, height),
+        let (clicked, picked) = ui
+            .with_layout(Layout::left_to_right(Align::Min), |ui| {
+                ui.spacing_mut().item_spacing.x = 0.0;
+                // The tint goes behind the line's text, once it is known
+                // whether its menu is open.
+                let behind = ui.painter().add(egui::Shape::Noop);
+                let edge = ui.max_rect().left();
+                // Two characters per level, as the design's `pre` indents.
+                let indent = depth as f32 * self.role.width(ui.ctx(), self.look.faces, "  ");
+                ui.add_space(indent);
+                let left = ui.cursor().left();
+                // Long strings (paths, hashes) break anywhere, as the design
+                // wraps them, not at the last space.
+                let mut text = job.text.unwrap_or_else(|| Text::new(self.look));
+                text.job_mut().wrap.max_width = ui.available_width().max(1.0);
+                text.job_mut().wrap.break_anywhere = true;
+                let laid = text.layout(ui.ctx());
+                let label = ui.add(Label::new(laid.galley).selectable(true));
+                // The menu is the node's: the label's id is its place, and
+                // the next row's document draws its lines in the same places.
+                let menu = crate::ui::menu::context_id(
+                    &label,
+                    label.id.with(target.id),
+                    self.look,
+                    self.palette,
+                    |ui| self.menu(ui),
+                );
+                if menu.is_some() {
+                    self.menu_now = Some(target.id);
+                }
+                if menu.is_some() || self.menu_was == Some(target.id) {
+                    let line = egui::Rect::from_x_y_ranges(
+                        edge..=ui.max_rect().right(),
+                        label.rect.y_range(),
                     );
-                    let near = ui.rect_contains_pointer(label.rect.union(rect));
-                    self.toggle(ui, rect, id, open, text, near)
+                    let tint = if self.look.terminal {
+                        self.palette.selection
+                    } else {
+                        self.palette.surface_hover
+                    };
+                    ui.painter()
+                        .set(behind, egui::Shape::rect_filled(line, 0.0, tint));
                 }
-                None => false,
+                let clicked = match toggle {
+                    Some((open, text, id)) => {
+                        let rect = egui::Rect::from_min_size(
+                            egui::pos2(left - TOGGLE, label.rect.top()),
+                            vec2(TOGGLE, height),
+                        );
+                        let near = ui.rect_contains_pointer(label.rect.union(rect));
+                        self.toggle(ui, rect, id, open, text, near)
+                    }
+                    None => false,
+                };
+                (clicked, menu.flatten())
+            })
+            .inner;
+        if let Some(pick) = picked {
+            self.copy(ui.ctx(), pick, target.name);
+        }
+        clicked
+    }
+
+    /// A line's menu: Copy value, and Copy path but on the root, whose
+    /// path is its column. Returns what was picked.
+    fn menu(&self, ui: &mut Ui) -> Option<Pick> {
+        let mut picked = None;
+        let value = self.look.label(&gettext(self.locale, "Copy value"));
+        let item = crate::ui::menu::Item::action(&value);
+        if item.show(ui, self.look, self.palette).clicked() {
+            picked = Some(Pick::Value);
+        }
+        if !self.place.is_empty() {
+            let path = self.look.label(&gettext(self.locale, "Copy path"));
+            let item = crate::ui::menu::Item::action(&path);
+            if item.show(ui, self.look, self.palette).clicked() {
+                picked = Some(Pick::Path);
             }
-        })
-        .inner
+        }
+        // egui closes the menu on a pointer's click; a pick by key or by a
+        // screen reader closes it here.
+        if picked.is_some() {
+            ui.close();
+        }
+        picked
+    }
+
+    /// Copies the value of the node drawn now, or its path, and says so,
+    /// naming the node by `name`.
+    fn copy(&self, ctx: &egui::Context, pick: Pick, name: &str) {
+        let Field {
+            column,
+            kind,
+            engine,
+            ..
+        } = self.field;
+        let (text, said) = match pick {
+            Pick::Value => (
+                crate::json_part::value(self.source, &self.place),
+                gettext(self.locale, "Copied {path}"),
+            ),
+            Pick::Path => (
+                crate::json_part::path(self.source, &self.place, engine, column, kind),
+                gettext(self.locale, "Copied the path to {path}"),
+            ),
+        };
+        if let Some(text) = text {
+            ctx.copy_text(text);
+            let said = crate::i18n::fill(&self.look.label(&said), &[("{path}", name)]);
+            crate::ui::toast::say(ctx, &said);
+        }
     }
 
     /// The fold toggle of the node `id`. The id is the node's, not the
````

The menu that names its node:

````diff
diff --git a/src/ui/menu.rs b/src/ui/menu.rs
--- a/src/ui/menu.rs
+++ b/src/ui/menu.rs
@@ -485,7 +485,22 @@
     palette: &Palette,
     add: impl FnOnce(&mut Ui) -> R,
 ) -> Option<R> {
+    let id = egui::Popup::default_response_id(target);
+    context_id(target, id, look, palette, add)
+}
+
+/// [`context`] with the pop-up's id given: one that names what the menu
+/// is for, where `target`'s own id names only its place (a line of a
+/// document, which the next row's document draws in the same place).
+pub fn context_id<R>(
+    target: &Response,
+    id: egui::Id,
+    look: &Look,
+    palette: &Palette,
+    add: impl FnOnce(&mut Ui) -> R,
+) -> Option<R> {
     egui::Popup::context_menu(target)
+        .id(id)
         .frame(frame(look, palette))
         .show(|ui| rows(ui, 0.0, add))
         .map(|shown| shown.inner)
````

The panel passes the engine and the field:

````diff
diff --git a/src/ui/row_panel.rs b/src/ui/row_panel.rs
--- a/src/ui/row_panel.rs
+++ b/src/ui/row_panel.rs
@@ -1211,6 +1211,10 @@
                 texts,
                 copy_key: source.table,
                 fresh: fresh.as_ref(),
+                engine: crate::json_part::Engine::of(
+                    workspace.driver,
+                    workspace.server_version.value.as_deref(),
+                ),
             };
             egui::ScrollArea::vertical()
                 .auto_shrink([false, false])
@@ -1479,6 +1483,8 @@
     /// The form of the new row the panel shows. `None` for a row that is
     /// loaded: a page's, a result's.
     fresh: Option<&'a Fresh>,
+    /// The engine a document's paths are written for.
+    engine: crate::json_part::Engine,
 }
 
 /// What is pending in the column `col` of the row `texts` is of.
@@ -2732,8 +2738,14 @@
             ui.add_space(if look.terminal { 10.0 } else { 6.0 });
         }
         let id = Id::new(("row-panel-json", tab, tab_id, request, row, col));
+        let field = json_view::Field {
+            name: &column_name,
+            column: &column.name,
+            kind: column.kind,
+            engine: skin.engine,
+        };
         if look.terminal {
-            json_view::show(ui, id, &doc, &column_name, locale, palette, look);
+            json_view::show(ui, id, &doc, field, locale, palette, look);
         } else {
             Frame::new()
                 .fill(palette.window)
@@ -2744,7 +2756,7 @@
                 .inner_margin(egui::Margin::symmetric(12, 10))
                 .show(ui, |ui| {
                     ui.set_width(ui.available_width());
-                    json_view::show(ui, id, &doc, &column_name, locale, palette, look);
+                    json_view::show(ui, id, &doc, field, locale, palette, look);
                 });
         }
         return shown;
````

- [ ] **Step 4: Make the catalogs**

Run `assets/i18n/update.sh`, which adds the four new messages to the template and the catalogs. Then fill them:

```bash
python3 - <<'EOF'
import pathlib
words = {
    'ru': {
        "Copied the path to {path}": "Скопирован путь к {path}",
        "Copied {path}": "Скопировано: {path}",
        "Copy path": "Копировать путь",
        "Copy value": "Копировать значение",
    },
    'pt-BR': {
        "Copied the path to {path}": "Caminho de {path} copiado",
        "Copied {path}": "{path} copiado",
        "Copy path": "Copiar caminho",
        "Copy value": "Copiar valor",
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

Expected: each catalog says `2470 translated messages.`

- [ ] **Step 5: Run the tests to see them pass**

Run: `~/.cargo/bin/cargo test --locked -p tabletist --lib -- ui::tests::a_line_`

Expected:

```text
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3185 filtered out; finished in 0.46s
```

- [ ] **Step 6: Run the full check**

Expected: every step passes.

- [ ] **Step 7: Commit**

```bash
git add src/ui/json_view.rs src/ui/menu.rs src/ui/row_panel.rs src/ui/mod.rs assets/i18n
git commit -m "Copy one part of a JSON value, or its path, from its line's menu in the row panel"
```

### Task 3: The guide says how

**Files:** Modify `docs/_guide/browsing-data.md`.

- [ ] **Step 1: Write it under The row panel**

````diff
diff --git a/docs/_guide/browsing-data.md b/docs/_guide/browsing-data.md
--- a/docs/_guide/browsing-data.md
+++ b/docs/_guide/browsing-data.md
@@ -86,6 +86,18 @@
 
 A very large value is shown up to 256 KiB. Copying it gives the whole
 value.
+
+Right-click a line of a JSON document for one part of it. **Copy value**
+copies that part: a string without its quotes, a number as it is stored,
+an object or an array as the database wrote it. **Copy path** copies an
+expression that reads it, ready to paste into a query:
+`image_data->'metadata'->>'filename'` on PostgreSQL,
+`image_data->>'$.metadata.filename'` on MySQL and SQLite,
+`image_data->>'/metadata/filename'` on a Files connection (DuckDB), and
+`JSON_VALUE(image_data, '$.metadata.filename')` on MariaDB and BigQuery.
+An object or an array reads as JSON (`->`, `JSON_QUERY`), a value as
+text. On PostgreSQL a text column that holds JSON is cast to `jsonb` first.
+The whole document's first and last lines offer only **Copy value**.
 
 A foreign key has a link next to it that opens the row it points to.
 
````

- [ ] **Step 2: Run the full check, and the website's**

Run the full check, then `cd docs && bin/check` (as `docs.yml` does on the pull request).

Expected: every step passes; the tests 5,829 passed, 0 failed; `HTML-Proofer finished successfully.`

- [ ] **Step 3: Commit**

```bash
git add docs/_guide/browsing-data.md
git commit -m "Say in the guide how to copy one part of a JSON value, or its path"
```

## Not done in this plan

- **The keyboard** (run 2): the tree's lines taking focus, keys that copy the value and the path, a key that opens the menu, Omarchy's way into the tree from its field. Its keys are drawn on the canvas before its spec.
- **The hand test, in both looks**, on a real backend with the Bookshop demo database: right-click lines of `book_covers.image_data` (a string, a number, `metadata`, its closing line, the root), paste each path into the SQL editor and run it on PostgreSQL, MySQL, MariaDB, SQLite and a Files connection (DuckDB), and compare with the boards `MacJsonCopy` and `OmarchyJsonCopy` (canvas version 231). Drag across a line to select its text and copy it: the menu must not have taken that away. The by-eye look of the menu and the tint is not covered by the tests.
- **BigQuery's paths are written, never run**: the review ran every engine's paths over 23 odd keys on PostgreSQL 17 (json and jsonb), MySQL 8.4, MariaDB 11.4, SQLite 3.54 and DuckDB 2.0, but there is no BigQuery to run them on here (`$."a\"b"`, `$."a\nb"`, `'…\'s…'`).
- **A key named twice** (only PostgreSQL's `json` and a text column keep two; jsonb and MySQL keep one): Copy value gives the one on the line, but Copy path names the key, which SQLite reads as the first and PostgreSQL's `json` as the last.
- **The Brazilian Portuguese** of the four new messages needs a native speaker's review.
