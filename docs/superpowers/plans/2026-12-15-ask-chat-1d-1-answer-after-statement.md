# Ask as a chat, trial step 1: the answer after its statement, its card in a gap — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An Ask answer lands after the statement the cursor was in when the request was sent, not under the whole script, and the block's card stands in a gap opened in the editor under the block, so the lines after it move down below the card; in both looks.

**Architecture:** The request remembers where it was sent from (`Ask.lands`, a byte and the script as it stood). When the answer comes, the app finds that statement again in the script as it is now and puts the block after it (`landing`, `Lands::At`), with what keeps both statements their own. The editor's layouter shifts the galley's rows under one line down by a height (`sql_gaps::open`); egui's caret, clicks and painting all read the rows' positions, so they follow. The card is drawn in that room; its height is remembered per editor and the frame is drawn again when it differs.

**Tech Stack:** Rust 1.98, egui 0.38 (crmne fork, rev f10a393), `epaint::Galley`, `tabletist_db::sql` (statements and tokens).

**Spec:** none yet. This is the code trial the prototype canvas asks for before run 1d enters `docs/superpowers/specs/2026-12-11-ai-assistant-design.md`. If gaps do not hold up in use, the branch is dropped and the spec is not changed.

**Boards:** `MacInlineStates` and `OmarchyChatStates` on the prototype canvas (https://claude.ai/artifact/4DsaEpNCBjXdggW8nPTR4q), the states "fresh ask lands after the statement" and "open thread". Read them before drawing anything. This step builds only the block and its card in the gap; the thread, the lens line, folding and the field in the gap come later.

---

## Before you start

- `cargo` is `~/.cargo/bin/cargo`. `$C` below means `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`. Never build in `/tmp`.
- zsh: write `${VAR}:x`, never name a variable `path`, chain commit steps with `&&`.
- Commits are signed through 1Password. "agent refused operation" means it is locked: stage, say so, wait. No attribution lines.
- The four checks (AGENTS.md): `$C fmt --all --check`, `$C clippy --locked --workspace --all-targets -- -D warnings`, `$C test --locked --workspace --all-targets --no-fail-fast` (the Redis probe test fails here on Valkey; known), `RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps`. Then `cd docs && npm run check`.
- No test calls the real provider. No design or pixel checks. Screenshots stay local, Bookshop demo data only.
- The script is never `Debug`-printed: `Landing` holds it and has a hand-written `Debug` that prints its length.
- Nothing decides by a statement's keywords or kind: where a block lands is read from the statements' and tokens' ranges, a whole statement's text compared for equality (to find it again after edits), and whether a comment token is closed (`*/`).
- Views do not mutate app state except a control's own value, a reported cursor, or a one-time flag; a view never gains an `App` argument.

## What this step builds, and what waits

Built: the answer after the cursor's statement (both looks; the Ask field stays where it is today, under the toolbar and on the `ask>` line); edits made while a request is out move where it lands; a refine's answer stays where its block was; gaps in the editor's galley; the card in the gap under its block; the SQL editor page.

Waits for the next steps (prototype canvas): the Ask field in the gap, threads with earlier turns, the lens line and folding, ⇧⌘K, Omarchy's thread focus mode, refining with a diff.

## Departures and choices, each needs Igor's yes in the PR

1. **Where the block lands:** after the statement the cursor was in when the request was sent (the one Run would pick), at the end of that statement's line, so a comment there stays with the statement, after an empty line. Where another statement's SQL starts on that line, right after the statement. Where only blank lines follow it, under the script exactly as before.
2. **A statement with no `;`** gets one on a line of its own before the block, and the block gets one where it has none, so neither runs into the statement after it. A block that ends in a `--` comment gets its `;` on a line of its own. Discard takes all of it out: the script is as it was, byte for byte.
3. **A comment or string that goes on past the statement's line** (a `/* ... */` over lines): the block lands right after the statement, before the comment, never inside it.
4. **Edits made while a request is out:** the block lands after the statement that still reads as it did when the request went, the one nearest where it was. Where none does (it was edited or deleted), the place is moved by the edits and the block lands after the statement found there, under the script where that is the last one: never at the moved byte itself, which can fall inside a statement.
5. **A refine's answer replaces its block where it stands**, wherever that is, as under the script before.
6. **The gap:** a press in the room around the card gives the script the keyboard and leaves the caret where it was, as the gutter does. The caret's ↓/↑ and vim's `j`/`k` step over the gap to the next line. While an Ask field is open on the tab (a refine too), the card is not drawn, as before, and the gap closes: the lines after the block move back up until the field closes.
7. **The card's height is known a frame late:** the gap is opened at the height the card was last drawn in that editor (kept per editor, and kept for its next block), and the frame is drawn again when it differs (`Context::request_discard`). The first frame after a block lands is drawn twice.
8. **The field fills its pane with a card showing**, as it does without one: before, it ended at the script's last line and the card followed it. A press under the script puts the caret at its end, as it does with no block.
9. **Line endings:** what goes in with the block is written with `\n`, as under the script before; a CRLF script gets mixed endings there, as it did.

## File structure

| File | What it holds |
|---|---|
| `crates/tabletist-core/src/model.rs` (modify) | `Landing` (a byte in the script as it stood, and where it is now), `Ask.lands` |
| `src/app/ask.rs` (modify) | `landing`, `closing`, `landed_at`, `Lands`, `put_block` at a byte, `take_block_out` returning the place, `send_ask` setting `lands` |
| `src/ui/sql_gaps.rs` (create) | `Gap` and `open`: a galley with its rows under a line moved down |
| `src/ui/mod.rs` (modify) | `pub mod sql_gaps;` |
| `src/ui/sql_text.rs` (modify) | `layouter` takes gaps; `card_gap`, `card_height_id`; the card drawn in the gap; `carded` goes |
| `src/ui/ddl.rs` (modify) | its two `layouter` calls pass no gaps |
| `src/ui/ask_tests.rs` (modify) | both looks' tests of the gap and the card |
| `docs/src/content/docs/sql-editor.md` (modify) | where the answer goes |

---

### Task 1: Where the answer lands

**Files:**
- Modify: `crates/tabletist-core/src/model.rs` (`Ask`, a new `Landing` after it, the last `mod tests`)
- Modify: `src/app/ask.rs` (`asked`, `put_block`, `take_block_out`, `send_ask`, new `landing`, `closing`, `landed_at`, `Lands`; tests)

- [ ] **Step 1: Write the failing tests**

The model's tests go at the start of `model.rs`'s last `mod tests`: `a_landing_follows_the_edits_made_around_it` and `a_landing_never_falls_inside_a_character`. The app's go before `a_block_under_a_script_with_no_semicolon_is_a_statement_of_its_own` in `src/app/ask.rs`: the helper `suggested_at`, `an_answer_lands_after_the_statement_the_cursor_was_in` (a table of cases), `a_block_never_lands_in_a_comment_and_never_runs_into_the_next_statement`, `an_answer_lands_where_the_edits_made_while_it_was_out_moved_its_statement`, `a_refine_puts_its_answer_where_the_block_was_after_a_comment_too` and `a_refine_of_a_block_between_statements_puts_its_answer_in_the_blocks_place`. They are the `#[test]` parts of the diffs in Step 3.

- [ ] **Step 2: Run them to see them fail**

Run: `$C test -q -p tabletist-core landing && $C test -q --lib -- app::ask`
Expected: does not compile (`Landing`, `Ask.lands` and `suggested_at`'s `lands` are not there).

- [ ] **Step 3: Write the code**

`model.rs`:

```diff
diff --git i/crates/tabletist-core/src/model.rs w/crates/tabletist-core/src/model.rs
index d7656b5d..3ba39486 100644
--- i/crates/tabletist-core/src/model.rs
+++ w/crates/tabletist-core/src/model.rs
@@ -7125,6 +7125,59 @@ pub struct Ask {
     /// block's place, while the block is still the script's as it was
     /// suggested.
     pub refines: bool,
+    /// Where the answer to the request out goes, as the script stood when
+    /// it was sent: set as it is sent.
+    pub lands: Option<Landing>,
+}
+
+/// A place in the script as it stood when a request was sent: the byte
+/// `at` of `then`. `Debug` is written by hand and prints the script's
+/// length, not the script.
+#[derive(Clone, PartialEq, Eq)]
+pub struct Landing {
+    pub at: usize,
+    pub then: String,
+}
+
+impl Landing {
+    /// Where `at` is in `now`, the script edited since: the same byte
+    /// where the edit came after it, moved by what the edit added or took
+    /// where it came before it, and the end of what the edit wrote where
+    /// the edit spans it.
+    pub fn in_script(&self, now: &str) -> usize {
+        let then = self.then.as_bytes();
+        let (at, now_bytes) = (self.at.min(then.len()), now.as_bytes());
+        let prefix = then
+            .iter()
+            .zip(now_bytes)
+            .take_while(|(a, b)| a == b)
+            .count();
+        let most = then.len().min(now_bytes.len()) - prefix;
+        let suffix = then
+            .iter()
+            .rev()
+            .zip(now_bytes.iter().rev())
+            .take(most)
+            .take_while(|(a, b)| a == b)
+            .count();
+        let moved = if at <= prefix {
+            at
+        } else if at >= then.len() - suffix {
+            at + now_bytes.len() - then.len()
+        } else {
+            now_bytes.len() - suffix
+        };
+        now.floor_char_boundary(moved)
+    }
+}
+
+impl std::fmt::Debug for Landing {
+    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
+        f.debug_struct("Landing")
+            .field("at", &self.at)
+            .field("then_bytes", &self.then.len())
+            .finish()
+    }
 }
 
 impl Ask {
@@ -7138,6 +7191,7 @@ impl Ask {
             added: Vec::new(),
             picking: None,
             refines: false,
+            lands: None,
         }
     }
 }
@@ -7152,6 +7206,7 @@ impl std::fmt::Debug for Ask {
             .field("added", &self.added.len())
             .field("picking", &self.picking)
             .field("refines", &self.refines)
+            .field("lands", &self.lands)
             .finish()
     }
 }
@@ -7270,10 +7325,12 @@ impl std::fmt::Debug for AskPhase {
 /// by hand and prints lengths, not text.
 #[derive(Clone, PartialEq, Eq)]
 pub struct Suggestion {
-    /// The block's bytes in `SqlTab::text`.
+    /// The block's bytes in `SqlTab::text`, with the `;` put after it
+    /// where it had none.
     pub range: std::ops::Range<usize>,
-    /// All the script gained: the newlines put before the block, and the
-    /// block. Discarding takes these bytes out again.
+    /// All the script gained: what was put before the block (newlines,
+    /// and a `;` for a statement before it that had none), and the block.
+    /// Discarding takes these bytes out again.
     pub added: std::ops::Range<usize>,
     /// The script as it was with the block in, to notice typing.
     pub with: String,
@@ -8470,6 +8527,39 @@ impl std::fmt::Debug for PasswordPrompt {
 mod tests {
     use super::*;
 
+    fn landing(at: usize, then: &str) -> Landing {
+        Landing {
+            at,
+            then: then.into(),
+        }
+    }
+
+    #[test]
+    fn a_landing_follows_the_edits_made_around_it() {
+        let then = "select 1;\nselect 3;";
+        // After it: where it was.
+        assert_eq!(landing(9, then).in_script("select 1;\nselect 3; -- x"), 9);
+        // Before it: moved by what the edit added or took.
+        assert_eq!(
+            landing(9, then).in_script("-- top\nselect 1;\nselect 3;"),
+            16
+        );
+        assert_eq!(landing(9, then).in_script(&then[2..]), 7);
+        // Unchanged.
+        assert_eq!(landing(9, then).in_script(then), 9);
+        // An edit across it: the end of what the edit wrote.
+        assert_eq!(landing(9, then).in_script("select 1 + 1; select 3;"), 14);
+    }
+
+    #[test]
+    fn a_landing_never_falls_inside_a_character() {
+        let then = "select 'é';";
+        let now = "select 'éé';";
+        let at = landing(9, then).in_script(now);
+        assert!(now.is_char_boundary(at));
+        assert_eq!(landing(99, then).in_script(then), then.len());
+    }
+
     #[test]
     fn changed_is_the_first_pane_on_the_sheet_and_not_yet_on_the_terminal_s() {
         assert_eq!(SettingsPane::listed()[0], SettingsPane::Changed);
```


`src/app/ask.rs`:

```diff
diff --git i/src/app/ask.rs w/src/app/ask.rs
index f856dba8..ebac2f23 100644
--- i/src/app/ask.rs
+++ w/src/app/ask.rs
@@ -1,7 +1,7 @@
 //! Ask, in a SQL editor: the field the person types a request in, the
 //! request as it goes to the backend, and the statement the assistant
-//! answers with, which lands under the script as a block to accept, to
-//! accept and run, or to discard. The schema goes with a request, never a
+//! answers with, which lands after the statement the cursor was in as a
+//! block to accept, to accept and run, or to discard. The schema goes with a request, never a
 //! row; the key is the backend's.
 
 use std::time::Instant;
@@ -18,7 +18,8 @@ use crate::i18n::gettext;
 use crate::json_part::Engine;
 use crate::managed::Managed;
 use crate::model::{
-    Action, Ask, AskPhase, ConnTabId, SentTo, SqlTab, Suggestion, TabId, WhatIsSent, Workspace,
+    Action, Ask, AskPhase, ConnTabId, Landing, SentTo, SqlTab, Suggestion, TabId, WhatIsSent,
+    Workspace,
 };
 use crate::settings::Settings;
 
@@ -306,32 +307,153 @@ impl ContextOf {
 /// The last `Context` worked out for a field, and what from.
 pub(crate) type ContextKept = std::sync::Arc<(ContextOf, Context)>;
 
-/// Puts the assistant's statement under `sql`'s script as a block of its
-/// own: after an empty line, or alone in an empty script. Under a script
-/// whose last statement has no `;` (`unterminated`) one goes on a line of
-/// its own first, so the block is a statement of its own to Run and Run
-/// all; discarding the block takes it out with it. A block still
+/// Where an answer goes in `text`, which `statements` split, for a
+/// request sent with the cursor at `at`: after the statement there, at
+/// the end of its line (a comment after it stays with it), or right after
+/// it where another starts on that line; and whether that statement has
+/// no `;`. `None` where nothing but blank follows there: the answer goes
+/// under the script.
+fn landing(
+    (statements, tokens): (&[tabletist_db::sql::Statement], &[tabletist_db::sql::Token]),
+    text: &str,
+    at: usize,
+) -> Option<(usize, bool)> {
+    let statement = tabletist_db::sql::statement_at(statements, at)?;
+    let end = statement.end.min(text.len());
+    let line_end = text[end..].find('\n').map_or(text.len(), |n| end + n);
+    // Not inside a comment or a string that goes on past the line: right
+    // after the statement then.
+    let inside = |token: &tabletist_db::sql::Token| {
+        token.range.start < line_end && line_end < token.range.end
+    };
+    let line_end = match tokens.iter().any(inside) {
+        true => end,
+        false => line_end,
+    };
+    // Another statement whose SQL starts on that line: right after this
+    // one. (A comment before a statement is part of it.)
+    let line = text[..end].bytes().filter(|b| *b == b'\n').count() + 1;
+    let shares = statements
+        .iter()
+        .any(|other| other.range.start >= end && other.first_line == line);
+    let place = if shares { end } else { line_end };
+    if text[place..].trim().is_empty() {
+        return None;
+    }
+    Some((place, statement.end == statement.range.end))
+}
+
+/// What goes after the block `sql` so that the statement after it is a
+/// statement of its own: nothing where its last code is a `;`; else a
+/// `;`, on a line of its own where the block ends in a comment that runs
+/// to the end of its line. Without `dialect`, a `;` unless it ends in
+/// one.
+fn closing(dialect: Option<tabletist_db::Dialect>, sql: &str) -> &'static str {
+    use tabletist_db::sql::TokenKind;
+    let Some(dialect) = dialect else {
+        return match sql.trim_end().ends_with(';') {
+            true => "",
+            false => ";",
+        };
+    };
+    let tokens = tabletist_db::sql::tokenize(dialect, sql);
+    let mut said = tokens
+        .iter()
+        .filter(|token| token.kind != TokenKind::Whitespace);
+    let last = said.clone().next_back();
+    let code = said.rfind(|token| token.kind != TokenKind::Comment);
+    if code.is_some_and(|token| token.kind == TokenKind::Semicolon) {
+        return "";
+    }
+    // `--` and `#` run to the end of the line; `/* */` closes.
+    let runs_on = last.is_some_and(|token| {
+        token.kind == TokenKind::Comment && !sql[token.range.clone()].ends_with("*/")
+    });
+    match runs_on {
+        true => "\n;",
+        false => ";",
+    }
+}
+
+/// Where the end of the statement `lands` was sent after is in `now`,
+/// which `statements` split: the end of the statement in `now` that reads
+/// as it did, the one nearest where the edits since moved it where it
+/// reads so more than once. Where none reads so (it was edited), where
+/// the edits moved its end (`Landing::in_script`).
+fn landed_at(
+    dialect: Option<tabletist_db::Dialect>,
+    lands: &Landing,
+    statements: &[tabletist_db::sql::Statement],
+    now: &str,
+) -> usize {
+    let moved = lands.in_script(now);
+    let Some(dialect) = dialect else {
+        return moved;
+    };
+    let then = tabletist_db::sql::statements(dialect, &lands.then);
+    let Some(sent) = then.iter().find(|statement| statement.end == lands.at) else {
+        return moved;
+    };
+    statements
+        .iter()
+        .filter(|statement| statement.text == sent.text)
+        .min_by_key(|statement| statement.end.abs_diff(moved))
+        .map_or(moved, |statement| statement.end)
+}
+
+/// Where a block goes in a script: under it, after its last statement
+/// (with whether that one has no `;`), or at a byte inside it, with what
+/// goes before and after the block there.
+#[derive(Clone, Debug, PartialEq, Eq)]
+enum Lands {
+    Under {
+        unterminated: bool,
+    },
+    /// At `byte`, with `gap` before the block and `close` after it.
+    At {
+        byte: usize,
+        gap: String,
+        close: &'static str,
+    },
+}
+
+/// Puts the assistant's statement into `sql`'s script as a block of its
+/// own, where `lands` says. Under the script: after an empty line, or
+/// alone in an empty script; after a last statement with no `;` one goes
+/// on a line of its own first, so the block is a statement of its own to
+/// Run and Run all. Inside it: between what `lands` puts before and
+/// after it.
+/// Discarding the block takes what it put in out with it. A block still
 /// suggested is the script's from here on. Under an editor that is
 /// `shown` the keyboard is not asked for: the editor takes it as it draws
 /// the block, where it is free to take
 /// (`sql_text::block_takes_keyboard`), and leaves it where the person is
 /// typing somewhere else. One behind another tab takes it when its tab
 /// comes to the front.
-fn put_block(sql: &mut SqlTab, answered: AskAnswered, shown: bool, unterminated: bool) {
+fn put_block(sql: &mut SqlTab, answered: AskAnswered, shown: bool, lands: Lands) {
     let AskAnswered { answer, sent, took } = answered;
     let before = sql.text.clone();
-    let from = sql.text.len();
-    let gap = match (&sql.text, unterminated) {
-        (text, _) if text.is_empty() => "",
-        (text, true) if text.ends_with('\n') => ";\n\n",
-        (_, true) => "\n;\n\n",
-        (text, false) if text.ends_with('\n') => "\n",
-        (_, false) => "\n\n",
+    let (from, start, end) = match lands {
+        Lands::Under { unterminated } => {
+            let from = sql.text.len();
+            let gap = match (&sql.text, unterminated) {
+                (text, _) if text.is_empty() => "",
+                (text, true) if text.ends_with('\n') => ";\n\n",
+                (_, true) => "\n;\n\n",
+                (text, false) if text.ends_with('\n') => "\n",
+                (_, false) => "\n\n",
+            };
+            sql.text.push_str(gap);
+            let start = sql.text.len();
+            sql.text.push_str(&answer.sql);
+            (from, start, sql.text.len())
+        }
+        Lands::At { byte, gap, close } => {
+            let block = format!("{gap}{}{close}", answer.sql);
+            sql.text.insert_str(byte, &block);
+            (byte, byte + gap.len(), byte + block.len())
+        }
     };
-    sql.text.push_str(gap);
-    let start = sql.text.len();
-    sql.text.push_str(&answer.sql);
-    let end = sql.text.len();
     let (asked, tables) = sql
         .ask
         .take()
@@ -371,19 +493,22 @@ fn answer_replaces_block(sql: &SqlTab, result: &Result<AskAnswered, AskFailure>)
     refines && statement && sql.suggested().is_some()
 }
 
-/// Takes the suggested block out of `sql`'s script with the newlines put
-/// before it, as Discard does, for the answer that refines it to go where
-/// it was. The script the editor last saw is kept for its undo.
-fn take_block_out(sql: &mut SqlTab) {
-    let Some(suggestion) = sql.suggestion.take() else {
-        return;
-    };
-    if sql.text.get(suggestion.added.clone()).is_none() {
-        return;
-    }
+/// Takes the suggested block out of `sql`'s script with what was put in
+/// with it, as Discard does, for the answer that refines it to go where
+/// it was: returns that byte, and what went before the block there. The
+/// script the editor last saw is kept for its undo.
+fn take_block_out(sql: &mut SqlTab) -> Option<(usize, String)> {
+    let suggestion = sql.suggestion.take()?;
+    let gap = sql
+        .text
+        .get(suggestion.added.start..suggestion.range.start)?;
+    let gap = gap.to_owned();
+    sql.text.get(suggestion.added.clone())?;
     let before = sql.text.clone();
+    let at = suggestion.added.start;
     sql.text.replace_range(suggestion.added, "");
     sql.pending_block.get_or_insert(before);
+    Some((at, gap))
 }
 
 impl App {
@@ -554,11 +679,28 @@ impl App {
             request,
             ask: Box::new(job),
         });
-        if let Some(ask) = self.sql_tab_mut(tab, id).and_then(|sql| sql.ask.as_mut()) {
-            ask.phase = AskPhase::Waiting {
-                request,
-                since: Instant::now(),
+        let dialect = self
+            .workspace(tab)
+            .and_then(|workspace| workspace.driver.dialect());
+        if let Some(sql) = self.sql_tab_mut(tab, id) {
+            // The end of the statement the cursor is in: an edit before it
+            // moves it, wherever in the statement the cursor was.
+            let statements = dialect
+                .map(|dialect| tabletist_db::sql::statements(dialect, &sql.text))
+                .unwrap_or_default();
+            let at = tabletist_db::sql::statement_at(&statements, sql.cursor)
+                .map_or(sql.cursor, |statement| statement.end);
+            let lands = Landing {
+                at,
+                then: sql.text.clone(),
             };
+            if let Some(ask) = sql.ask.as_mut() {
+                ask.phase = AskPhase::Waiting {
+                    request,
+                    since: Instant::now(),
+                };
+                ask.lands = Some(lands);
+            }
         }
     }
 
@@ -822,24 +964,58 @@ impl App {
             let conn = workspace.conn_id.0.clone();
             let sql = workspace.sql_tabs_mut().find(waits)?;
             let shown = tab.id == front && active == Some(sql.id);
-            if answer_replaces_block(sql, &result) {
-                take_block_out(sql);
-            }
-            // Whether the script's last statement has no `;` after it.
-            let unterminated = dialect.is_some_and(|dialect| {
-                let statements = tabletist_db::sql::statements(dialect, &sql.text);
-                let open = |last: &tabletist_db::sql::Statement| last.end == last.range.end;
-                statements.last().is_some_and(open)
-            });
-            Some((conn, sql, shown, unterminated))
+            // A refine's answer goes where its block was; any other after
+            // the statement the cursor was in as it was sent, wherever
+            // the script's edits since have moved it.
+            let replaced = match answer_replaces_block(sql, &result) {
+                true => take_block_out(sql),
+                false => None,
+            };
+            let statements = dialect
+                .map(|dialect| tabletist_db::sql::statements(dialect, &sql.text))
+                .unwrap_or_default();
+            let tokens = dialect
+                .map(|dialect| tabletist_db::sql::tokenize(dialect, &sql.text))
+                .unwrap_or_default();
+            let open = |last: &tabletist_db::sql::Statement| last.end == last.range.end;
+            let under = Lands::Under {
+                unterminated: statements.last().is_some_and(open),
+            };
+            let close = match &result {
+                Ok(answered) => closing(dialect, &answered.answer.sql),
+                Err(_) => "",
+            };
+            let lands = match replaced {
+                // Where it was, as it was, unless only blank follows now.
+                Some((byte, _)) if sql.text[byte..].trim().is_empty() => under,
+                Some((byte, gap)) => Lands::At { byte, gap, close },
+                None => {
+                    let sent_at = sql.ask.as_ref().and_then(|ask| ask.lands.as_ref());
+                    let at = sent_at.map(|lands| landed_at(dialect, lands, &statements, &sql.text));
+                    let split = (statements.as_slice(), tokens.as_slice());
+                    match at.and_then(|at| landing(split, &sql.text, at)) {
+                        Some((byte, unterminated)) => Lands::At {
+                            byte,
+                            gap: match unterminated {
+                                true => "\n;\n\n",
+                                false => "\n\n",
+                            }
+                            .to_owned(),
+                            close,
+                        },
+                        None => under,
+                    }
+                }
+            };
+            Some((conn, sql, shown, lands))
         });
-        let (conn, sql, shown, unterminated) = found?;
+        let (conn, sql, shown, lands) = found?;
         let phase = match result {
             Ok(answered) if answered.answer.sql.trim().is_empty() => {
                 AskPhase::Said(answered.answer.says)
             }
             Ok(answered) => {
-                put_block(sql, answered, shown, unterminated);
+                put_block(sql, answered, shown, lands);
                 return Some(conn);
             }
             Err(AskFailure::Key(TestFailed::NoKey)) => AskPhase::NotSetUp,
@@ -1818,6 +1994,203 @@ mod tests {
         assert_eq!(runs(&harness), [["EXPLAIN delete from users"]]);
     }
 
+    /// Asks `line` with the cursor at `cursor` in `script`, and gets
+    /// `block` back.
+    fn suggested_at(
+        harness: &mut Harness,
+        (tab, id): (ConnTabId, TabId),
+        (script, cursor): (&str, usize),
+        block: &str,
+    ) {
+        let editor = sql_mut(harness, tab, id);
+        editor.text = script.into();
+        editor.cursor = cursor;
+        let asked = ask(harness, tab, id, "the second one");
+        answered(harness, asked, Ok(answer(block, false)));
+    }
+
+    #[test]
+    fn an_answer_lands_after_the_statement_the_cursor_was_in() {
+        for (script, cursor, block, with) in [
+            // Between two statements, with an empty line before it.
+            (
+                "select 1;\nselect 3;",
+                0,
+                "select 2;",
+                "select 1;\n\nselect 2;\nselect 3;",
+            ),
+            // The cursor at the first statement's `;` is in it still.
+            (
+                "select 1;\nselect 3;",
+                9,
+                "select 2;",
+                "select 1;\n\nselect 2;\nselect 3;",
+            ),
+            // A comment after it on its line stays with it.
+            (
+                "select 1; -- one\nselect 3;",
+                3,
+                "select 2;",
+                "select 1; -- one\n\nselect 2;\nselect 3;",
+            ),
+            // Two on one line: right after the first.
+            (
+                "select 1; select 3;",
+                0,
+                "select 2;",
+                "select 1;\n\nselect 2; select 3;",
+            ),
+            // A block with no `;` gets one: the next statement is its own.
+            (
+                "select 1;\nselect 3;",
+                0,
+                "select 2",
+                "select 1;\n\nselect 2;\nselect 3;",
+            ),
+            // Comments after a statement with no `;` are part of it: under
+            // the script, as before.
+            (
+                "select 1 -- one\n-- two",
+                0,
+                "select 2;",
+                "select 1 -- one\n-- two\n;\n\nselect 2;",
+            ),
+            // A `;` on a line of its own, after a comment: after it.
+            (
+                "select 1 -- one\n;\nselect 3;",
+                0,
+                "select 2;",
+                "select 1 -- one\n;\n\nselect 2;\nselect 3;",
+            ),
+            // In the last statement: under the script, as before.
+            (
+                "select 1;\nselect 3;\n",
+                12,
+                "select 2;",
+                "select 1;\nselect 3;\n\nselect 2;",
+            ),
+        ] {
+            let (mut harness, tab, id) = editor();
+            suggested_at(&mut harness, (tab, id), (script, cursor), block);
+            let editor = sql(&harness, tab, id);
+            assert_eq!(editor.text, with, "{script:?} at {cursor}");
+            let suggestion = editor.suggested().expect("a block");
+            let read = &editor.text[suggestion.range.clone()];
+            assert_eq!(read.trim_end_matches(';'), block.trim_end_matches(';'));
+            assert_eq!(editor.go_to, Some(suggestion.range.start));
+            // Discard gives the script back byte for byte.
+            harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
+            assert_eq!(
+                sql(&harness, tab, id).text,
+                script,
+                "{script:?} at {cursor}"
+            );
+        }
+    }
+
+    #[test]
+    fn a_block_never_lands_in_a_comment_and_never_runs_into_the_next_statement() {
+        let split = |text: &str| -> Vec<String> {
+            let statements = tabletist_db::sql::statements(tabletist_db::Dialect::Sqlite, text);
+            statements
+                .into_iter()
+                .map(|statement| statement.text)
+                .collect()
+        };
+        for (script, block, with) in [
+            // A comment that goes on past the statement's line: right
+            // after the statement.
+            (
+                "select 1; /* note\nmore */\nselect 3;",
+                "select 2;",
+                "select 1;\n\nselect 2; /* note\nmore */\nselect 3;",
+            ),
+            // A block that ends in a line comment: its `;` on a line of
+            // its own.
+            (
+                "select 1;\nselect 3;",
+                "select 2 -- the second",
+                "select 1;\n\nselect 2 -- the second\n;\nselect 3;",
+            ),
+            // One that ends in a closed comment: after it.
+            (
+                "select 1;\nselect 3;",
+                "select 2 /* the second */",
+                "select 1;\n\nselect 2 /* the second */;\nselect 3;",
+            ),
+        ] {
+            let (mut harness, tab, id) = editor();
+            suggested_at(&mut harness, (tab, id), (script, 0), block);
+            let text = &sql(&harness, tab, id).text;
+            assert_eq!(text, with, "{script:?} with {block:?}");
+            assert_eq!(split(text).len(), 3, "{text:?}");
+        }
+    }
+
+    #[test]
+    fn a_refine_puts_its_answer_where_the_block_was_after_a_comment_too() {
+        let (mut harness, tab, id) = editor();
+        let script = "select 1; -- one\nselect 3;";
+        suggested_at(&mut harness, (tab, id), (script, 0), "select 2;");
+        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
+        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
+        let (session, request, _) = *asks(&harness).last().unwrap();
+        answered(
+            &mut harness,
+            (session, request),
+            Ok(answer("select 2, 2;", false)),
+        );
+        assert_eq!(
+            sql(&harness, tab, id).text,
+            "select 1; -- one\n\nselect 2, 2;\nselect 3;"
+        );
+        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
+        assert_eq!(sql(&harness, tab, id).text, script);
+    }
+
+    #[test]
+    fn an_answer_lands_where_the_edits_made_while_it_was_out_moved_its_statement() {
+        let (mut harness, tab, id) = editor();
+        let editor = sql_mut(&mut harness, tab, id);
+        editor.text = "select 1;\nselect 3;".into();
+        editor.cursor = 0;
+        let asked = ask(&mut harness, tab, id, "the second one");
+        // Typed above it, and after it, while the request is out.
+        let editor = sql_mut(&mut harness, tab, id);
+        editor.text.insert_str(0, "select 0;\n");
+        editor.text.push_str("\nselect 4;");
+        answered(&mut harness, asked, Ok(answer("select 2;", false)));
+        assert_eq!(
+            sql(&harness, tab, id).text,
+            "select 0;\nselect 1;\n\nselect 2;\nselect 3;\nselect 4;"
+        );
+    }
+
+    #[test]
+    fn a_refine_of_a_block_between_statements_puts_its_answer_in_the_blocks_place() {
+        let (mut harness, tab, id) = editor();
+        suggested_at(
+            &mut harness,
+            (tab, id),
+            ("select 1;\nselect 3;", 0),
+            "select 2;",
+        );
+        harness.app.apply(Action::RefineAi { tab, sql_tab: id });
+        harness.app.apply(Action::SendAsk { tab, sql_tab: id });
+        let (session, request, _) = *asks(&harness).last().unwrap();
+        answered(
+            &mut harness,
+            (session, request),
+            Ok(answer("select 2, 2;", false)),
+        );
+        assert_eq!(
+            sql(&harness, tab, id).text,
+            "select 1;\n\nselect 2, 2;\nselect 3;"
+        );
+        harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
+        assert_eq!(sql(&harness, tab, id).text, "select 1;\nselect 3;");
+    }
+
     #[test]
     fn a_block_under_a_script_with_no_semicolon_is_a_statement_of_its_own() {
         for (script, with) in [
```


- [ ] **Step 4: Run them to see them pass**

Run: `$C test -q -p tabletist-core landing && $C test -q --lib -- ask`
Expected: all pass, the UI's Ask tests too: a block asked for with the cursor in the last statement lands under the script, as before.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/model.rs src/app/ask.rs && git commit -m "Put an Ask answer after the statement it was asked from"
```

### Task 2: Gaps in the editor's galley

**Files:**
- Create: `src/ui/sql_gaps.rs`
- Modify: `src/ui/mod.rs`, `src/ui/sql_text.rs` (`layouter` and its callers), `src/ui/ddl.rs`

- [ ] **Step 1: Write the failing tests**

Add `pub mod sql_gaps;` to `src/ui/mod.rs` (after `pub mod sql_editor;`), and create `src/ui/sql_gaps.rs` with `Gap` as below, `open` as a stub, and the tests:

```rust
pub fn open(galley: Arc<Galley>, gaps: &[Gap]) -> Arc<Galley> {
    let _ = gaps;
    galley
}
```

The four tests at the end of `sql_gaps.rs` below: the rows under a gap move down by its height and the galley grows; gaps add up, and one under the last line only grows the galley; a gap of no height, or under no line, opens nothing; a click in the rows under a gap finds their text, and the caret goes by them.

- [ ] **Step 2: Run them to see them fail**

Run: `$C test -q --lib -- sql_gaps`
Expected: the three tests that open a gap fail (rows not moved, galley not grown); `a_gap_of_no_height_or_under_no_line_opens_nothing` passes.

- [ ] **Step 3: Write the code**

`src/ui/sql_gaps.rs`:

```rust
//! Room the SQL editor leaves open between two lines of its script, for
//! what it draws there and is not the script: the card of a block the
//! assistant suggested. The rows under a gap move down by its height, so
//! the caret, a click, the gutter's numbers and the bands behind the text
//! all go by where the rows are drawn, and the gap holds no text.

use std::sync::Arc;

use egui::Galley;

/// Room `height` tall under the 1-based `line` of a script: under its
/// last row, where a long line wraps to several.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub line: usize,
    pub height: f32,
}

/// `galley`, a script laid out one galley row per row the editor shows,
/// with `gaps` open: each row under a gap's line moves down by its
/// height, and the galley grows by them all. A gap under a line the
/// script does not have, or of no height, opens nothing.
pub fn open(galley: Arc<Galley>, gaps: &[Gap]) -> Arc<Galley> {
    let under = |line: usize| -> f32 {
        gaps.iter()
            .filter(|gap| gap.line == line && gap.height > 0.0)
            .map(|gap| gap.height)
            .sum()
    };
    if gaps.iter().all(|gap| gap.height <= 0.0) {
        return galley;
    }
    let mut galley = Arc::unwrap_or_clone(galley);
    let (mut line, mut down) = (1, 0.0);
    for row in &mut galley.rows {
        row.pos.y += down;
        if row.ends_with_newline {
            down += under(line);
            line += 1;
        }
    }
    // The last line has no newline after it.
    down += under(line);
    galley.rect.max.y += down;
    galley.mesh_bounds.max.y += down;
    Arc::new(galley)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` laid out in egui's own font, a row per line.
    fn laid(text: &str) -> Arc<Galley> {
        let mut galley = None;
        let mut harness = crate::testing::Harness::new();
        harness.frame_with(|ui| {
            let font = egui::FontId::monospace(13.0);
            let laid = ui.fonts_mut(|fonts| {
                fonts.layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
            });
            galley = Some(laid);
        });
        galley.expect("laid out")
    }

    fn tops(galley: &Galley) -> Vec<f32> {
        galley.rows.iter().map(|row| row.pos.y).collect()
    }

    #[test]
    fn the_rows_under_a_gap_move_down_by_its_height_and_the_galley_grows() {
        let before = laid("select 1;\nselect 2;\nselect 3;");
        let after = open(
            before.clone(),
            &[Gap {
                line: 1,
                height: 40.0,
            }],
        );
        let (was, is) = (tops(&before), tops(&after));
        assert_eq!(is[0], was[0]);
        assert_eq!(is[1], was[1] + 40.0);
        assert_eq!(is[2], was[2] + 40.0);
        assert_eq!(after.rect.height(), before.rect.height() + 40.0);
        // The text is the same text: a gap holds none.
        assert_eq!(after.text(), before.text());
    }

    #[test]
    fn gaps_add_up_and_one_under_the_last_line_only_grows_the_galley() {
        let before = laid("a\nb\nc");
        let gaps = [
            Gap {
                line: 1,
                height: 10.0,
            },
            Gap {
                line: 2,
                height: 5.0,
            },
            Gap {
                line: 3,
                height: 7.0,
            },
        ];
        let after = open(before.clone(), &gaps);
        let (was, is) = (tops(&before), tops(&after));
        assert_eq!(is, [was[0], was[1] + 10.0, was[2] + 15.0]);
        assert_eq!(after.rect.height(), before.rect.height() + 22.0);
    }

    #[test]
    fn a_gap_of_no_height_or_under_no_line_opens_nothing() {
        let before = laid("a\nb");
        let none = Gap {
            line: 1,
            height: 0.0,
        };
        assert!(Arc::ptr_eq(&open(before.clone(), &[none]), &before));
        let past = Gap {
            line: 9,
            height: 30.0,
        };
        assert_eq!(tops(&open(before.clone(), &[past])), tops(&before));
    }

    #[test]
    fn a_click_in_the_rows_under_a_gap_finds_their_text_and_the_caret_goes_by_them() {
        let before = laid("select 1;\nselect 2;");
        let after = open(
            before.clone(),
            &[Gap {
                line: 1,
                height: 50.0,
            }],
        );
        let second = after.rows[1].rect();
        let was = before.rows[1].rect();
        assert!(second.top() >= was.top() + 50.0, "{second:?} {was:?}");
        // Where the second line was is in the gap now: not on it.
        let gap = after.cursor_from_pos(egui::vec2(was.left() + 1.0, was.center().y));
        assert!(gap.index.0 < 10, "{}", gap.index.0);
        let at = after.cursor_from_pos(egui::vec2(second.left() + 1.0, second.center().y));
        // "select 1;\n" is ten characters: the click is on the second line.
        assert_eq!(at.index.0, 10);
        let caret = after.pos_from_cursor(egui::text::CCursor::new(12));
        assert!(caret.top() >= second.top() && caret.bottom() <= second.bottom());
    }
}
```


`mod.rs`, `ddl.rs`, and `layouter` in `sql_text.rs` with its test callers:

```diff
diff --git i/src/ui/ddl.rs w/src/ui/ddl.rs
index 6ee946db..b5893960 100644
--- i/src/ui/ddl.rs
+++ w/src/ui/ddl.rs
@@ -677,7 +677,8 @@ impl Lines<'_> {
         let digit = role.width(ui.ctx(), look.faces, "0");
         let gutter = (digits as f32 * digit + 14.0 + 8.0).ceil().max(52.0);
         let top = 10.0;
-        let mut layouter = sql_text::layouter(look, palette, self.dialect, self.id, false);
+        let mut layouter =
+            sql_text::layouter(look, palette, self.dialect, self.id, false, Vec::new());
         let galley = layouter(ui, &text, f32::INFINITY);
         let text_pane = Rect::from_min_max(pos2(rect.left() + gutter, rect.top()), rect.max);
         let mut child = ui.new_child(UiBuilder::new().id_salt(self.id).max_rect(text_pane));
@@ -1176,7 +1177,8 @@ impl Field<'_> {
         }
         ui.data_mut(|data| data.insert_temp(had, has));
         let font = role.font_id(look.faces);
-        let mut layouter = sql_text::layouter(look, palette, self.dialect, self.id, false);
+        let mut layouter =
+            sql_text::layouter(look, palette, self.dialect, self.id, false, Vec::new());
         // A link to a part asked for its line at the top: where the code's
         // own rows lay it.
         let jump: Option<usize> = ui.data_mut(|data| data.remove_temp(self.id.with("jump")));
diff --git i/src/ui/sql_text.rs w/src/ui/sql_text.rs
index 84f9b64c..00f917c3 100644
--- i/src/ui/sql_text.rs
+++ w/src/ui/sql_text.rs
@@ -17,6 +17,7 @@ use crate::model::{Action, Completion, ConnTabId, SqlTab, TabId, TextPrint};
 use crate::settings::Indent;
 use crate::theme::{Look, Palette};
 use crate::typography::{Text, TextRole};
+use crate::ui::sql_gaps::Gap;
 use crate::ui::{Paint, widgets};
 use crate::vim;
 
@@ -201,13 +202,14 @@ pub fn scroll_offset(ctx: &egui::Context, tab: ConnTabId, id: TabId) -> Option<e
 /// A text edit layouter for the editor `id` that colours `dialect`'s
 /// tokens. It wraps a long line at the width it is given where `wraps`
 /// (Settings › Editor's Wrap), and otherwise never: one galley row per
-/// line, and the lines scroll.
+/// line, and the lines scroll. It leaves `gaps` open between lines.
 pub fn layouter(
     look: &Look,
     palette: &Palette,
     dialect: Dialect,
     id: Id,
     wraps: bool,
+    gaps: Vec<Gap>,
 ) -> impl FnMut(&Ui, &dyn egui::TextBuffer, f32) -> Arc<Galley> + use<> {
     let (faces, role, palette) = (look.faces, role(look), *palette);
     move |ui, buffer, width| {
@@ -225,7 +227,7 @@ pub fn layouter(
         if wraps && width.is_finite() {
             laid = laid.wrap(width);
         }
-        laid.layout(ui.ctx()).galley
+        super::sql_gaps::open(laid.layout(ui.ctx()).galley, &gaps)
     }
 }
 
@@ -2403,7 +2438,7 @@ mod tests {
         let mut harness = crate::testing::Harness::new();
         harness.frame_with(|ui| {
             let id = Id::unique("an editor");
-            let mut layouter = layouter(&look, &palette, Dialect::Postgres, id, false);
+            let mut layouter = layouter(&look, &palette, Dialect::Postgres, id, false, Vec::new());
             // A width to wrap at is not taken: lines scroll instead.
             galleys.push(layouter(ui, &long, 100.0));
             galleys.push(layouter(ui, &String::new(), 100.0));
@@ -2453,7 +2488,7 @@ mod tests {
         let mut harness = crate::testing::Harness::new();
         harness.frame_with(|ui| {
             let id = Id::unique("an editor");
-            let mut wrapping = layouter(&look, &palette, Dialect::Postgres, id, true);
+            let mut wrapping = layouter(&look, &palette, Dialect::Postgres, id, true, Vec::new());
             galleys.push(wrapping(ui, &long, 300.0));
             galleys.push(wrapping(ui, &String::new(), 300.0));
             galleys.push(wrapping(ui, &"a\nb\n".to_owned(), 300.0));
```


`edit` in `sql_text.rs` passes no gaps yet, after `field.wraps,` in its `layouter(` call:

```rust
        field.wraps,
        Vec::new(),
    );
```

- [ ] **Step 4: Run them to see them pass**

Run: `$C test -q --lib -- sql_gaps sql_text ddl`
Expected: all pass; nothing else changes, since no caller opens a gap yet.

- [ ] **Step 5: Commit**

```bash
git add src/ui/sql_gaps.rs src/ui/mod.rs src/ui/sql_text.rs src/ui/ddl.rs && git commit -m "Let the SQL editor's layout leave a gap under a line"
```

### Task 3: The card in the gap under its block

**Files:**
- Modify: `src/ui/sql_text.rs` (`draw_text`, `suggestion_card`, `edit`; `carded` goes; new `card_height_id`, `card_gap`)
- Modify: `src/ui/ask_tests.rs` (at the end)
- Modify: `docs/src/content/docs/sql-editor.md` (the Ask section)

- [ ] **Step 1: Write the failing tests**

At the end of `src/ui/ask_tests.rs`:

```diff
diff --git i/src/ui/ask_tests.rs w/src/ui/ask_tests.rs
index 86dd7de8..cb56e7e9 100644
--- i/src/ui/ask_tests.rs
+++ w/src/ui/ask_tests.rs
@@ -2884,3 +2884,126 @@ fn plus_in_omarchy_s_card_lists_the_tables_and_x_takes_the_last_out() {
     assert!(!picking(&harness, tab, id));
     assert!(asking(&harness, tab, id));
 }
+
+/// Two statements: a block asked for with the cursor in the first lands
+/// between them.
+const TWO: &str = "select 1;\nselect 3;";
+/// [`TWO`] with the block after its first statement: the block is line 3,
+/// and `select 3;` line 4, from its 21st character.
+const BETWEEN: &str = "select 1;\n\nselect 2;\nselect 3;";
+
+/// The number the gutter writes for the 1-based `line`, absolute, in the
+/// look: Omarchy writes a suggested line's with a `+` before it.
+fn number(harness: &Harness, line: usize, suggested: bool) -> String {
+    match suggested && harness.app.look.terminal {
+        true => format!("+ {line}"),
+        false => line.to_string(),
+    }
+}
+
+/// Where the node that reads `text` sits, whatever it is: the card's
+/// sentence is a label in the Mac's look, and text in Omarchy's.
+fn said_at(tree: &egui::accesskit::TreeUpdate, text: &str) -> Option<egui::Rect> {
+    let (_, node) = tree
+        .nodes
+        .iter()
+        .find(|(_, node)| node.label().or_else(|| node.value()) == Some(text))?;
+    let rect = node.bounds()?;
+    Some(egui::Rect::from_min_max(
+        egui::pos2(rect.x0 as f32, rect.y0 as f32),
+        egui::pos2(rect.x1 as f32, rect.y1 as f32),
+    ))
+}
+
+#[test]
+fn a_block_lands_after_the_cursors_statement_with_its_card_in_a_gap_under_it() {
+    for look in looks() {
+        for wraps in [false, true] {
+            let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
+            harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
+            harness.app.settings.wrap = wraps;
+            put_cursor(&mut harness, tab, id, 0);
+            suggest(&mut harness, BLOCK);
+            let at = format!("terminal {}, wraps {wraps}", look.terminal);
+            assert_eq!(sql(&harness, tab, id).text, BETWEEN, "{at}");
+            let tree = harness.settle();
+            let card = said_at(&tree, "What it does.").expect("the card's sentence");
+            let block = harness.painted_rect(&number(&harness, 3, true));
+            let block = block.expect("the block's number");
+            let after = harness.painted_rect(&number(&harness, 4, false));
+            let after = after.expect("the next line's number");
+            // The block, then its card, then the line after it.
+            assert!(block.bottom() <= card.top(), "{at}: {block:?} {card:?}");
+            assert!(after.top() >= card.bottom(), "{at}: {after:?} {card:?}");
+            // Discard takes out what went in: the script is as it was.
+            harness.app.apply(Action::DiscardAi { tab, sql_tab: id });
+            assert_eq!(sql(&harness, tab, id).text, TWO, "{at}");
+        }
+    }
+}
+
+#[test]
+fn a_press_in_the_gap_around_the_card_keeps_the_caret_and_the_keyboard() {
+    for look in looks() {
+        let (mut harness, tab, id) = editor(look, Driver::Sqlite, TWO);
+        harness.app.settings.line_numbers = Some(crate::settings::LineNumbers::Absolute);
+        put_cursor(&mut harness, tab, id, 0);
+        suggest(&mut harness, BLOCK);
+        let caret = sql(&harness, tab, id).cursor;
+        let tree = harness.settle();
+        let card = said_at(&tree, "What it does.").expect("the card's sentence");
+        let block = harness.painted_rect(&number(&harness, 3, true)).unwrap();
+        // Just over the card's sentence, under the block's line: in the
+        // gap, over the text's side.
+        assert!(block.bottom() < card.top() - 3.0);
+        let pos = egui::pos2(card.left() + 2.0, card.top() - 3.0);
+        let press = |pressed| egui::Event::PointerButton {
+            pos,
+            button: egui::PointerButton::Primary,
+            pressed,
+            modifiers: Modifiers::NONE,
+        };
+        harness.frame(vec![egui::Event::PointerMoved(pos)]);
+        harness.frame(vec![press(true)]);
+        harness.frame(vec![press(false)]);
+        harness.settle();
+        let editor = sql(&harness, tab, id);
+        assert_eq!(editor.cursor, caret, "terminal {}", look.terminal);
+        assert!(editor.suggested().is_some());
+        assert!(editor_has_keyboard(&harness, tab, id));
+    }
+}
+
+/// A guard more than a test of the gap itself, which `sql_gaps`' own
+/// tests move the caret over: the keys still go from line to line with
+/// the card between them.
+#[test]
+fn the_caret_goes_over_the_gap_between_the_block_and_the_next_line() {
+    // The Mac's arrows, which go by the rows drawn.
+    let (mut harness, tab, id) = editor(Look::macos(), Driver::Sqlite, TWO);
+    put_cursor(&mut harness, tab, id, 0);
+    suggest(&mut harness, BLOCK);
+    put_cursor(&mut harness, tab, id, 11);
+    harness.press(Key::ArrowDown, Modifiers::NONE);
+    assert_eq!(sql(&harness, tab, id).cursor, 21);
+    harness.press(Key::ArrowUp, Modifiers::NONE);
+    assert_eq!(sql(&harness, tab, id).cursor, 11);
+    assert!(sql(&harness, tab, id).suggested().is_some());
+    // Omarchy's `j`, which goes by the script's lines.
+    let (mut harness, tab, id) = editor(Look::omarchy(), Driver::Sqlite, TWO);
+    vim_mode(&mut harness, false);
+    put_cursor(&mut harness, tab, id, 0);
+    suggest(&mut harness, BLOCK);
+    assert!(!harness.vim_inserting());
+    put_cursor(&mut harness, tab, id, 11);
+    for (key, text, at) in [(Key::J, "j", 21), (Key::K, "k", 11)] {
+        harness.frame(vec![
+            crate::testing::key(key, Modifiers::NONE),
+            egui::Event::Text(text.into()),
+            crate::testing::release(key, Modifiers::NONE),
+        ]);
+        harness.settle();
+        assert_eq!(sql(&harness, tab, id).cursor, at, "{text}");
+    }
+    assert!(sql(&harness, tab, id).suggested().is_some());
+}
```


- [ ] **Step 2: Run them to see them fail**

Run: `$C test -q --lib -- ui::ask_tests`
Expected: two new tests fail, as the card is drawn under the whole script, under `select 3;`, not between the block and it: `a_block_lands_after_the_cursors_statement_with_its_card_in_a_gap_under_it` and `a_press_in_the_gap_around_the_card_keeps_the_caret_and_the_keyboard`. `the_caret_goes_over_the_gap_between_the_block_and_the_next_line` passes already: it guards that ↓/↑ and `j`/`k` still go from line to line once the card stands between them.

- [ ] **Step 3: Write the code**

`src/ui/sql_text.rs`, against the file as Task 2 left it (`edit`'s `Vec::new()` becomes `gaps.to_vec()`; the docs that said "under the script" say where the card is now):

```diff
--- a/src/ui/sql_text.rs
+++ b/src/ui/sql_text.rs
@@ -140,7 +140,7 @@
     })
 }
 
-/// Whether a block that landed under `sql`'s script since its editor last
+/// Whether a block that landed in `sql`'s script since its editor last
 /// drew brings the keyboard to the script as the editor draws it: where
 /// the keyboard is free to take (`keyboard_is_free`). The block's keys
 /// are its own from that frame on.
@@ -525,7 +525,7 @@
     /// `:` typed in vim's normal or visual mode.
     prompt: bool,
     /// The app changed the script since the last frame: a block the
-    /// assistant suggested went under it, or came out.
+    /// assistant suggested went in, or came out.
     landed: bool,
     /// What the card under a suggested block asks for.
     asked: Vec<Action>,
@@ -791,7 +791,7 @@
 /// The editor's text field, scrolling beside the gutter, and the gutter's
 /// press (not the preview's). With `card` (the editor's connection tab,
 /// and what it draws with), the card of a block the assistant suggested
-/// stands under the script and scrolls with it.
+/// stands in a gap under the block and scrolls with it.
 fn draw_text(
     ui: &mut Ui,
     sql_tab: &mut SqlTab,
@@ -813,9 +813,11 @@
         .id_salt("scroll")
         .auto_shrink([false, false])
         .show(&mut child, |ui| {
-            let mut edited = edit(ui, sql_tab, field);
+            // The card of a suggested block stands in a gap under it.
+            let gap = card.and_then(|_| card_gap(ui.ctx(), sql_tab, field));
+            let mut edited = edit(ui, sql_tab, field, gap.as_slice());
             if let Some((tab, paint)) = card
-                && carded(sql_tab, field)
+                && let Some(gap) = gap
             {
                 // Under the text; the terminal look's stands 12 in from
                 // the pane's sides, under the gutter too.
@@ -826,7 +828,7 @@
                         text_pane.right() - 16.0,
                     ),
                 };
-                suggestion_card(ui, sql_tab, &mut edited, across, (tab, paint));
+                suggestion_card(ui, sql_tab, &mut edited, (across, gap), (tab, paint));
             }
             edited
         });
@@ -877,39 +879,72 @@
     (edited, place)
 }
 
-/// Whether the card of a suggested block stands under `sql_tab`'s script
-/// in `field`: the field then ends at its last line, where it fills its
-/// pane else.
-fn carded(sql_tab: &SqlTab, field: &Field<'_>) -> bool {
-    !field.read_only && sql_tab.suggested().is_some()
+/// Where the height of the card under the editor `editor`'s suggested
+/// block, as it was last drawn, is kept.
+fn card_height_id(editor: Id) -> Id {
+    editor.with("card-height")
 }
 
-/// The card of the block the assistant suggested, under the script and
-/// `across` the pane: it stays put when a long line scrolls sideways. It
-/// is brought into view in the frame its block lands. What its buttons
-/// ask for goes to `edited`.
+/// The gap the card of the block suggested in `sql_tab` stands in, in
+/// `field`: under the block's last line, as tall as the card was last
+/// drawn with the room over and under it. None where no card shows: no
+/// block, the preview's field, or a field open that refines the block,
+/// which is what there is to read and press then.
+fn card_gap(ctx: &egui::Context, sql_tab: &SqlTab, field: &Field<'_>) -> Option<Gap> {
+    if field.read_only || sql_tab.ask.is_some() {
+        return None;
+    }
+    let suggestion = sql_tab.suggested()?;
+    let before = sql_tab.text.get(..suggestion.range.end)?;
+    let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
+    let height = ctx.data(|data| data.get_temp::<f32>(card_height_id(field.id)));
+    Some(Gap {
+        line,
+        height: height.unwrap_or_default(),
+    })
+}
+
+/// The card of the block the assistant suggested, in `gap` under the
+/// block and `across` the pane: it stays put when a long line scrolls
+/// sideways. It is brought into view in the frame its block lands. A
+/// press in the gap around it gives the script the keyboard and moves
+/// no caret. Where the card is drawn taller or shorter than the gap was
+/// opened for, the gap takes its height and the frame is drawn again.
+/// What its buttons ask for goes to `edited`.
 fn suggestion_card(
     ui: &mut Ui,
     sql_tab: &SqlTab,
     edited: &mut Edited,
-    across: egui::Rangef,
+    (across, gap): (egui::Rangef, Gap),
     (tab, paint): (ConnTabId, Paint),
 ) {
     let Some(suggestion) = sql_tab.suggested() else {
         return;
     };
-    // While the field refines the block, the field is what there is to
-    // read and press.
-    if sql_tab.ask.is_some() {
-        return;
-    }
     // 10 under the block's last line, and 12 under the card; the
     // terminal look's 4 and 4.
     let (over, below) = match paint.look.terminal {
         true => (4.0, 4.0),
         false => (10.0, 12.0),
     };
-    let under = edited.response.rect.bottom();
+    let starts = line_rows(&edited.galley);
+    let Some(line) = edited.span(&starts, &(gap.line..=gap.line)) else {
+        return;
+    };
+    let under = line.max;
+    let room = Rect::from_x_y_ranges(
+        ui.max_rect().x_range(),
+        egui::Rangef::new(under, under + gap.height),
+    );
+    // A press there gives the script the keys, as the gutter does, and
+    // leaves its caret where it was. It senses a drag too: a press the
+    // text's own drag took would put the caret there.
+    let gap_id = edited.response.id.with("card-gap");
+    let pressed = ui.interact(room, gap_id, Sense::click_and_drag());
+    if pressed.is_pointer_button_down_on() || pressed.clicked() {
+        ui.memory_mut(|memory| memory.request_focus(edited.response.id));
+        edited.focused = true;
+    }
     let place = Rect::from_x_y_ranges(across, egui::Rangef::new(under + over, f32::INFINITY));
     let mut child = ui.new_child(
         egui::UiBuilder::new()
@@ -923,10 +958,13 @@
     child.set_clip_rect(Rect::from_x_y_ranges(reach, clip.y_range()));
     edited.asked = super::ask::card(&mut child, paint, tab, sql_tab.id, suggestion);
     let drawn = child.min_rect();
-    // The scrolled content grows by the card: a sliver down its side.
-    let left = ui.max_rect().left();
-    let sliver = Rect::from_min_max(pos2(left, under), pos2(left + 1.0, drawn.bottom() + below));
-    ui.allocate_rect(sliver, Sense::hover());
+    let height = (over + drawn.height() + below).round();
+    let id = card_height_id(edited.response.id);
+    ui.data_mut(|data| data.insert_temp(id, height));
+    if (height - gap.height).abs() >= 0.5 {
+        ui.ctx()
+            .request_discard("the card's gap takes the card's height");
+    }
     if edited.landed {
         ui.scroll_to_rect(drawn.expand(8.0), None);
     }
@@ -2085,7 +2123,7 @@
 }
 
 /// The text field itself: edits the tab's text and reports its cursor.
-fn edit(ui: &mut Ui, sql_tab: &mut SqlTab, field: &Field<'_>) -> Edited {
+fn edit(ui: &mut Ui, sql_tab: &mut SqlTab, field: &Field<'_>, gaps: &[Gap]) -> Edited {
     // What waited from the frame before goes first.
     restore_later(ui, field);
     let inserted = insert_completion(ui.ctx(), field.id, sql_tab);
@@ -2141,14 +2179,8 @@
     let line = ui.fonts_mut(|fonts| fonts.row_height(&font)) + ui.spacing().extra_text_line_spacing;
     let (top, least_bottom) = (8.0, 8.0);
     let room = (ui.available_height() - top - least_bottom).max(line);
-    // With a suggested block's card under the script, the field ends at
-    // its last line: the card follows it.
-    let (rows, bottom) = if carded(sql_tab, field) {
-        (1.0, 0.0)
-    } else {
-        let rows = (room / line).floor();
-        (rows, (least_bottom + room - rows * line).floor())
-    };
+    let rows = (room / line).floor();
+    let bottom = (least_bottom + room - rows * line).floor();
     let margin = Margin {
         left: field.left,
         right: 16,
@@ -2161,7 +2193,7 @@
         field.dialect,
         field.id,
         field.wraps,
-        Vec::new(),
+        gaps.to_vec(),
     );
     // Wrapped, as wide as the pane, which the layouter wraps at.
     let width = if field.wraps {
@@ -2677,7 +2709,7 @@
                     indent: Indent::Tab,
                     wraps: false,
                 };
-                focused = edit(ui, sql, &field).focused;
+                focused = edit(ui, sql, &field, &[]).focused;
             });
         });
         // As `Harness::frame_with` does: a delta dropped unapplied panics.
```


- [ ] **Step 4: Run them to see them pass**

Run: `$C test -q --lib -- ask sql_gaps sql_text`
Expected: all pass, in both looks, with Wrap on and off.

- [ ] **Step 5: The page**

```diff
diff --git i/docs/src/content/docs/sql-editor.md w/docs/src/content/docs/sql-editor.md
index d010a9ac..f1f5652b 100644
--- i/docs/src/content/docs/sql-editor.md
+++ w/docs/src/content/docs/sql-editor.md
@@ -198,10 +198,12 @@ typed), or is what you typed already, :key[Enter] stays a line break.
 **Ask**:look[ (Cmd/Ctrl+K; Ctrl+K in the Omarchy look)]{all}:look[ (:key[Mod+K])]{mac win linux}:look[ (:key[Ctrl+K], with the keyboard in the script)]{omarchy} opens a line :look[under the toolbar (in the Omarchy look, an `ask>` line at the foot of the editor)]{all}:look[under the toolbar]{mac win linux}:look[at the foot of the editor, `ask>`,]{omarchy} where you describe the
 query you want in plain words. :key[Enter] sends it to the assistant, and :key[Esc]
 closes the line, or cancels a request that is still out. The answer is
-written under your script as a block marked in green, with a sentence
-saying what it does and what the assistant assumed. A reading that is
-only a guess is marked as one. Nothing runs by itself, and the script
-you had is not changed.
+written after the statement your cursor was in when you sent the
+request, after an empty line (under the script when that statement is
+the last), as a block marked in green. A card under the block says what
+it does and what the assistant assumed, and the lines after the block
+move down to make room for it. A reading that is only a guess is marked
+as one. Nothing runs by itself, and the script you had is not changed.
 
 :look[On macOS, Windows and Linux a **Context** line under the field names the tables your words and your script mention.]{all}:look[A **Context** line under the field names the tables your words and your script mention.]{mac win linux} What is sent is your request, the whole script in the editor, and the
 schema: the columns and keys of the tables you name, and the names of
```


- [ ] **Step 6: The four checks, the site, and a look**

Run the four checks and `cd docs && npm run check`. Then a throwaway `#[ignore]` scene in `src/shots.rs` (not committed): the Bookshop script of three statements, the cursor in the second, an answer of five lines; render both looks light and dark, crop with `magick`, and compare with the boards by eye: the block after the statement, its card under it, the next statement under the card. Remove the scene before committing.

- [ ] **Step 7: Commit**

```bash
git add src/ui/sql_text.rs src/ui/ask_tests.rs docs/src/content/docs/sql-editor.md && git commit -m "Draw an Ask block's card in a gap under the block"
```

## After the tasks

The final review found what the tasks missed, fixed in one more commit:

- **Run, Run all and Explain skipped every statement after a waiting block that changes data**, because `unaccepted` in `src/app.rs` took everything ending after the block's start for the block's. It now takes only what overlaps the block (`the_statements_after_a_waiting_block_between_them_are_the_persons`).
- The SQL editor page's Run all and Refine paragraphs say where the block goes and what `;` it gets.
- Typing that moves the block's line draws the frame again, so the gap never stands under the old line.
- The card's Refine… and Discard in the gap are the card's (`the_card_s_buttons_in_the_gap_are_the_card_s_not_the_script_s`).


- Open the PR with the departures above for Igor's yes, and the hand test he can run: the demo database, three statements, the cursor in the middle one, ⌘K, a request; then Accept, Discard, Refine…, ⌘Z, and a click and the arrow keys over the gap; Omarchy the same with `ctrl+k`, `j`/`k`, `tab`, `esc`.
- The spec is not changed in this PR. Whether gaps hold up decides whether run 1d goes on.
