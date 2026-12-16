# AI assistant 2a: Needs a choice — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When a request reads two ways in the schema, the assistant asks instead of writing; the person picks a reading, the request goes again with it, and the pick is remembered for the connection and sent with its later requests.

**Architecture:** The answer's JSON shape gains `phrase`, `question` and `choices`; `ask::ask` turns them into `Answer.question`. A new pure module, `assistant::readings`, holds a connection's remembered readings and writes them into the user message. The app keeps them per saved connection in `assistant_readings.json` (as `table_lists.json` is kept), puts them on `AskJob`, and shows a question as a new `AskPhase::Choosing` with its own card in both looks. Forgetting is a chip's × (classic) and `f` on Omarchy's What is sent? card.

**Tech Stack:** Rust 1.98, egui, `serde`/`serde_json`, the session backend, the keymap, gettext `.po` files.

**Spec:** `docs/superpowers/specs/2026-12-11-ai-assistant-design.md`, section "Run 2", part 2a, and decisions 9, 10 and 12. Run 1 (#445, #447, #456, #458, #462) is merged.

**Boards:** `MacAiRun2` panels 1 and 2, `OmarchyAiRun2` panels 1 and 2, card 2 of `MacAiStates` and `OmarchyAiStates` (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6, version 296). Read the boards before drawing anything; take control states (radio, buttons, chips) from the Components artboards (`MacComponents`, `MacComponentsDark`, `OmarchyComponents`).

---

## Before you start

- `$C` below means `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`. Never build in `/tmp`.
- zsh: write `${VAR}:x`, never name a variable `path`, chain commit steps with `&&`.
- Commits are signed through 1Password. "agent refused operation" means it is locked: stage, say so, wait. No attribution lines.
- The four checks (AGENTS.md): `$C fmt --all --check`, `$C clippy --locked --workspace --all-targets -- -D warnings`, `$C test --locked --workspace --all-targets --no-fail-fast` (the Redis probe test fails here on Valkey; known), `RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps`. Then `assets/i18n/update.sh` and `cd docs && npm run check`.
- No test calls the real provider. No design or pixel checks. Screenshots stay local, Bookshop demo data only.
- The API key, the request, the script, the SQL, the question, the choices and the readings are never `Debug`-printed or logged: every new type that holds them gets a hand-written `Debug` that prints lengths and counts only.
- Nothing decides by a statement's name.
- Keys are spelled only in `crates/tabletist-core/src/keymap.rs`.
- Views do not mutate app state except a control's own value, a reported cursor, or a one-time flag taken with `std::mem::take`; a view never gains an `App` argument; a view never paints a control's focus ring.
- Terminal-look strings are lower-case in source.

## What the design asks, and what this PR builds

| Board says | Built | Why |
|---|---|---|
| Question card under the field, radio rows, Continue ↩, Refine…, "Remembered for Bookshop · dev", Discard esc | As drawn; the connection's name and environment come from the workspace | — |
| Omarchy card over `ask>` with `j/k choose · enter continue · ctrl+k refine · esc drop` | As drawn, keys bound under a new `When::Choosing` | The card holds the keyboard, as What is sent? does |
| "remembered" chip with × (classic) | As drawn | — |
| What is sent? lists "Remembered readings: N"; Omarchy `f` forgets | As drawn; classic adds a "Forget" link on that line | The classic popover needs a way to forget all, as Omarchy's `f` does |
| Footer `sent:` line counts remembered readings (Omarchy panel 2) | As drawn | — |

## Departures and choices, each needs Igor's yes in the PR

1. **A question is a Log row whose result is `question`** (beside `ok`, `error`, `refused`, `cancelled`); its `params` gain `"question": true`. The request that follows a pick is a row of its own.
2. **A question with fewer than two choices is shown as an answer with no statement** (its `says`, or the question's words when `says` is empty), so a malformed question never leaves the person with nothing to pick.
3. **Choices are capped at four**; the instructions ask for two to four and the app shows the first four.
4. **A reading is matched to a chip by its phrase, case and surrounding space ignored.** The assistant is told to repeat a known reading's phrase in `assumed`; a chip whose phrase matches none shows without the mark.
5. **Readings of a connection that is not saved live while the app runs** and are dropped at quit, as `table_lists` does.
6. **The classic What is sent? popover gets a "Forget" link** on the "Remembered readings: N" line (the board draws the line only).
7. **At most 50 readings per connection**: a new one past that drops the oldest. They travel in every request of the connection.

## File structure

| File | What it holds |
|---|---|
| `crates/tabletist-core/src/assistant/readings.rs` (create) | `Reading`, `remember`, `forget`, `said` (the "Known readings" text), the file's load/save shape |
| `crates/tabletist-core/src/assistant.rs` (modify) | `pub mod readings;` |
| `crates/tabletist-core/src/assistant/ask.rs` (modify) | instructions, `shape()`, `Shaped`, `Choice`, `Question`, `Answer.question`, `Asked.readings`, `body()` |
| `crates/tabletist-core/src/paths.rs` (modify) | `assistant_readings_file()` |
| `crates/tabletist-core/src/backend.rs` (modify) | `StateFile::AssistantReadings` and its save arm |
| `crates/tabletist-core/src/backend/ask.rs` (modify) | `AskJob.readings`, passed into `Asked`; Log result `question` |
| `crates/tabletist-core/src/model.rs` (modify) | `AskPhase::Choosing`, `Action`s for choosing and forgetting |
| `crates/tabletist-core/src/keymap.rs` (modify) | `When::Choosing`, its four commands, `ForgetReadings` under `When::SentCard` |
| `src/app.rs` (modify) | `App.readings`, loading, saving, dropping a deleted connection's |
| `src/app/ask.rs` (modify) | `asked()` → `Choosing`; the actions; `AskJob.readings` |
| `src/ui/ask.rs` (modify) | classic `choice_card`, the chip's mark and ×, the What is sent line; Omarchy `terminal_choice_card`, its key row, the `sent:` count, the card's `f` |
| `src/ui/keys.rs` (modify) | the choice card's keys; `f` in `sent_card_keys` |
| `src/ui/ask_tests.rs` (modify) | the UI tests below |
| `assets/i18n/*.po`, `.pot` | the new strings, ru and pt-BR |
| `docs/src/content/docs/sql-editor.md`, `keyboard-shortcuts.md` | the pages |

---

### Task 1: Remembered readings, the pure part

**Files:**
- Create: `crates/tabletist-core/src/assistant/readings.rs`
- Modify: `crates/tabletist-core/src/assistant.rs` (add `pub mod readings;` beside `pub mod ask;`)

- [ ] **Step 1: Write the failing tests** at the bottom of the new file:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn read(phrase: &str, reading: &str) -> Reading {
        Reading { phrase: phrase.into(), reading: reading.into() }
    }

    #[test]
    fn a_new_pick_for_the_same_phrase_replaces_the_old() {
        let mut kept = vec![read("published", "book_editions.created_at")];
        remember(&mut kept, read(" Published ", "book_editions.published_on"));
        assert_eq!(kept, vec![read("Published", "book_editions.published_on")]);
    }

    #[test]
    fn past_the_limit_the_oldest_goes() {
        let mut kept: Vec<Reading> = (0..LIMIT).map(|n| read(&format!("p{n}"), "t.c")).collect();
        remember(&mut kept, read("new", "t.d"));
        assert_eq!(kept.len(), LIMIT);
        assert_eq!(kept[0].phrase, "p1");
        assert_eq!(kept.last().unwrap().phrase, "new");
    }

    #[test]
    fn forgetting_matches_the_phrase_whatever_its_case() {
        let mut kept = vec![read("published", "a.b"), read("this year", "c.d")];
        assert!(forget(&mut kept, "PUBLISHED"));
        assert_eq!(kept, vec![read("this year", "c.d")]);
        assert!(!forget(&mut kept, "nothing"));
    }

    #[test]
    fn the_text_sent_names_each_reading_and_none_says_nothing() {
        assert_eq!(said(&[]), "");
        assert_eq!(
            said(&[read("published", "book_editions.published_on")]),
            "Known readings:\n- \"published\" means book_editions.published_on\n\n"
        );
    }

    #[test]
    fn a_file_value_this_version_cannot_read_is_kept_aside() {
        let file: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_str(
            r#"{"a":[{"phrase":"p","reading":"t.c"}],"b":"from a newer version"}"#,
        )
        .unwrap();
        let (read_back, unread) = from_file(file);
        assert_eq!(read_back["a"], vec![read("p", "t.c")]);
        assert!(unread.contains_key("b"));
        let written = to_file(&read_back, &unread);
        assert_eq!(written["b"], "from a newer version");
        assert_eq!(written["a"][0]["reading"], "t.c");
    }

    #[test]
    fn debug_prints_no_words() {
        let shown = format!("{:?}", read("secret words", "secret.column"));
        assert!(!shown.contains("secret"), "{shown}");
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `$C test --locked -p tabletist-core assistant::readings`
Expected: FAIL to compile, `Reading`, `remember`, `forget`, `said`, `from_file`, `to_file`, `LIMIT` not found.

- [ ] **Step 3: Write the module**

```rust
//! The readings a person picked when a request read two ways: kept per
//! saved connection and sent with its later requests, so the assistant
//! does not ask again. They are the person's choices, never values read
//! from the database.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The most readings a connection keeps: a new one past it drops the
/// oldest. Every request of the connection carries them all.
pub const LIMIT: usize = 50;

/// One pick: the request's words and the column they were read as.
/// `Debug` is written by hand and prints no text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub phrase: String,
    pub reading: String,
}

impl std::fmt::Debug for Reading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reading")
            .field("phrase_bytes", &self.phrase.len())
            .field("reading_bytes", &self.reading.len())
            .finish()
    }
}

/// Whether `a` and `b` are the same phrase: case and the space around
/// them aside.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Keeps `new`, trimmed, in place of a reading of the same phrase, last.
pub fn remember(kept: &mut Vec<Reading>, new: Reading) {
    let new = Reading {
        phrase: new.phrase.trim().to_owned(),
        reading: new.reading.trim().to_owned(),
    };
    kept.retain(|old| !same(&old.phrase, &new.phrase));
    kept.push(new);
    if kept.len() > LIMIT {
        let over = kept.len() - LIMIT;
        kept.drain(..over);
    }
}

/// Forgets the reading of `phrase`. Whether there was one.
pub fn forget(kept: &mut Vec<Reading>, phrase: &str) -> bool {
    let before = kept.len();
    kept.retain(|old| !same(&old.phrase, phrase));
    kept.len() != before
}

/// What goes before the request in the user message. Empty when there
/// are none.
pub fn said(kept: &[Reading]) -> String {
    if kept.is_empty() {
        return String::new();
    }
    let mut text = String::from("Known readings:\n");
    for reading in kept {
        text.push_str(&format!("- \"{}\" means {}\n", reading.phrase, reading.reading));
    }
    text.push('\n');
    text
}

/// Each connection's readings, by its id.
pub type Kept = BTreeMap<String, Vec<Reading>>;
/// The file's other values, as it had them: a newer version may have
/// written them.
pub type Unread = BTreeMap<String, serde_json::Value>;

/// The file's values this version reads, and the others kept aside.
pub fn from_file(file: Unread) -> (Kept, Unread) {
    let mut kept = Kept::new();
    let mut unread = Unread::new();
    for (id, value) in file {
        match serde_json::from_value::<Vec<Reading>>(value.clone()) {
            Ok(readings) => {
                kept.insert(id, readings);
            }
            Err(_) => {
                unread.insert(id, value);
            }
        }
    }
    (kept, unread)
}

/// The file as it is written: `unread` as it was, `kept` over it.
pub fn to_file(kept: &Kept, unread: &Unread) -> Unread {
    let mut file = unread.clone();
    for (id, readings) in kept {
        if !readings.is_empty() {
            file.insert(id.clone(), serde_json::json!(readings));
        }
    }
    file
}
```

- [ ] **Step 4: Run the tests**

Run: `$C test --locked -p tabletist-core assistant::readings`
Expected: PASS, 6 tests.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/assistant.rs crates/tabletist-core/src/assistant/readings.rs && git commit -m "Keep the readings a person picked, per connection, and say them to the assistant"
```

### Task 2: The answer's question, and readings in the request

**Files:**
- Modify: `crates/tabletist-core/src/assistant/ask.rs` (`INSTRUCTIONS`, `Asked`, `Answer`, `Shaped`, `shape()`, `body()`, `ask()`, tests)

- [ ] **Step 1: Write the failing tests** in `mod tests` of `ask.rs`. First give the test `asked()` its new field, `readings: Vec::new(),`, and change `ONE` to the new shape:

```rust
const ONE: &str = r#"{"sql":"select 1","says":"One.","assumed":[],"changes_data":false,"phrase":"","question":"","choices":[]}"#;
```

Then add:

```rust
#[test]
fn an_ambiguous_request_comes_back_as_a_question() {
    let text = r#"{"sql":"","says":"","assumed":[],"changes_data":false,
        "phrase":"published","question":"\"Published\" could mean two columns. Which one?",
        "choices":[{"reading":"book_editions.published_on","note":"date"},
                   {"reading":"book_editions.created_at","note":"timestamp · when the row was added"}]}"#;
    let (answer, _) = served(ok(&said(text)), &asked());
    let answer = answer.unwrap();
    assert!(answer.sql.is_empty());
    let question = answer.question.expect("a question");
    assert_eq!(question.phrase, "published");
    assert_eq!(question.choices.len(), 2);
    assert_eq!(question.choices[0].reading, "book_editions.published_on");
}

#[test]
fn a_question_with_one_choice_is_no_question() {
    let text = r#"{"sql":"","says":"Cannot tell.","assumed":[],"changes_data":false,
        "phrase":"published","question":"Which?","choices":[{"reading":"a.b","note":""}]}"#;
    let (answer, _) = served(ok(&said(text)), &asked());
    let answer = answer.unwrap();
    assert!(answer.question.is_none());
    assert_eq!(answer.says, "Cannot tell.");
}

#[test]
fn a_question_keeps_four_choices_at_most() {
    let choice = r#"{"reading":"t.c","note":""}"#;
    let text = format!(
        r#"{{"sql":"","says":"","assumed":[],"changes_data":false,"phrase":"p","question":"Which?","choices":[{c},{c},{c},{c},{c}]}}"#,
        c = choice
    );
    let (answer, _) = served(ok(&said(&text)), &asked());
    assert_eq!(answer.unwrap().question.unwrap().choices.len(), 4);
}

#[test]
fn known_readings_go_before_the_request() {
    let mut asked = asked();
    asked.readings = vec![crate::assistant::readings::Reading {
        phrase: "published".into(),
        reading: "book_editions.published_on".into(),
    }];
    let (_, request) = served(ok(&said(ONE)), &asked);
    let body: serde_json::Value = serde_json::from_str(request.last().unwrap()).unwrap();
    assert_eq!(
        body["messages"][0]["content"],
        "Script:\nselect 2\n\nKnown readings:\n- \"published\" means book_editions.published_on\n\nRequest: one row"
    );
}
```

Extend the existing shape assertions in `the_request_carries_the_schema_cached_and_asks_for_the_answers_shape` so `required` lists the three new fields.

- [ ] **Step 2: Run them to see them fail**

Run: `$C test --locked -p tabletist-core assistant::ask`
Expected: FAIL to compile (`readings`, `question` unknown).

- [ ] **Step 3: Implement.** Add the types beside `Assumed`:

```rust
/// One reading of an ambiguous phrase the person may pick. `Debug`
/// prints no text.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Choice {
    /// A column, as `table.column`.
    pub reading: String,
    /// A few words on it: its type, what it holds.
    pub note: String,
}

impl std::fmt::Debug for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Choice").finish_non_exhaustive()
    }
}

/// The most choices a question shows.
pub const MAX_CHOICES: usize = 4;

/// What the assistant asks when the request reads two ways. `Debug`
/// prints no text.
#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    /// The request's words that read two ways.
    pub phrase: String,
    /// The question, in the assistant's words.
    pub says: String,
    /// Two to [`MAX_CHOICES`] readings.
    pub choices: Vec<Choice>,
}

impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Question")
            .field("choices", &self.choices.len())
            .finish_non_exhaustive()
    }
}
```

Add `pub question: Option<Question>,` to `Answer` (and `.field("question", &self.question.is_some())` to its `Debug`), `pub readings: Vec<crate::assistant::readings::Reading>,` to `Asked` (and `.field("readings", &self.readings.len())`). Add to `Shaped`:

```rust
    phrase: String,
    question: String,
    choices: Vec<Choice>,
```

and to `shape()`'s `properties`, then `required`:

```rust
            "phrase": {"type": "string"},
            "question": {"type": "string"},
            "choices": {"type": "array", "items": {
                "type": "object",
                "properties": {
                    "reading": {"type": "string"},
                    "note": {"type": "string"}
                },
                "required": ["reading", "note"],
                "additionalProperties": false
            }}
```

`"required": ["sql", "says", "assumed", "changes_data", "phrase", "question", "choices"]`.

In `body()`:

```rust
    let known = crate::assistant::readings::said(&asked.readings);
    let said = match asked.script.is_empty() {
        true => format!("{known}Request: {}", asked.request),
        false => format!("Script:\n{}\n\n{known}Request: {}", asked.script, asked.request),
    };
```

In `ask()`, after `shaped` is read:

```rust
    let mut choices = shaped.choices;
    choices.truncate(MAX_CHOICES);
    let question = (shaped.sql.trim().is_empty() && choices.len() >= 2).then(|| Question {
        phrase: shaped.phrase,
        says: shaped.question.clone(),
        choices,
    });
    // A question that offers nothing to pick says its words as an answer
    // with no statement would.
    let says = match (question.is_none(), shaped.says.trim().is_empty()) {
        (true, true) if shaped.sql.trim().is_empty() => shaped.question,
        _ => shaped.says,
    };
```

and build `Answer { sql: shaped.sql, says, assumed: shaped.assumed, changes_data: shaped.changes_data, question, used: … }`.

Append to `INSTRUCTIONS`, before the script paragraph:

```text
If a word of the request could mean two or more columns of this schema and the request does not say which, do not guess: leave \"sql\" empty, put the request's words in \"phrase\", the question in \"question\", and two to four readings in \"choices\", each a column as table.column in \"reading\" with a few words on it in \"note\". Otherwise leave \"phrase\" and \"question\" empty and \"choices\" empty.

Known readings, when given, are the person's earlier choices: follow them, do not ask about them again, and list each one you use in \"assumed\" with the same phrase.
```

- [ ] **Step 4: Fix every other `Answer { … }` and `Asked { … }` literal** the compiler names (`backend/ask.rs` `prepared`, `src/ui/ask_tests.rs` `suggest_flagged`, `src/app/ask.rs` tests): `question: None`, `readings: Vec::new()` for now (Task 4 fills `readings`).

- [ ] **Step 5: Run the tests**

Run: `$C test --locked -p tabletist-core assistant::`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add -A crates/tabletist-core src && git commit -m "Let the assistant ask which reading a phrase means, and send it the known ones"
```

### Task 3: The readings file, kept by the app

**Files:**
- Modify: `crates/tabletist-core/src/paths.rs:145` (beside `table_lists_file`)
- Modify: `crates/tabletist-core/src/backend.rs:400-445` (`StateFile`)
- Modify: `src/app.rs` (fields near `table_lists` at :201, loading at :492, saving beside `save_table_lists` at :6266, a deleted connection at :3696)

- [ ] **Step 1: Write the failing test** in `src/app.rs`'s test module beside the table-list tests (find them with `grep -n "table_lists" src/app.rs src/ui/appearance_settings_tests.rs`; mirror `appearance_settings_tests.rs:227`):

```rust
#[test]
fn remembered_readings_are_saved_per_saved_connection_and_go_with_a_deleted_one() {
    let mut harness = crate::test_harness::app_with_saved_connection("Bookshop");
    let id = harness.app.connections.connections[0].id.0.clone();
    harness.app.remember_reading(&id, Reading { phrase: "published".into(), reading: "book_editions.published_on".into() });
    let saved = harness.app.backend.sent.iter().rev().find_map(|command| match command {
        Command::Save { file: StateFile::AssistantReadings(file), path } => Some((file.clone(), path.clone())),
        _ => None,
    }).expect("saved");
    assert!(saved.1.ends_with("assistant_readings.json"));
    assert_eq!(saved.0[&id][0]["phrase"], "published");
    harness.app.delete_connection_for_test(&id);
    assert!(harness.app.readings_of(&id).is_empty());
}
```

Use whatever helper the neighbouring table-list test uses to make an app with a saved connection and to delete it; the names above stand for those helpers, take the real ones from that test.

- [ ] **Step 2: Run it to see it fail**

Run: `$C test --locked --bin tabletist remembered_readings`
Expected: FAIL to compile.

- [ ] **Step 3: Implement.**

`paths.rs`:

```rust
    /// The readings each connection's person picked for the assistant.
    pub fn assistant_readings_file(&self) -> PathBuf {
        self.state.join("assistant_readings.json")
    }
```

`backend.rs` `StateFile`:

```rust
    /// The assistant's remembered readings, by connection id: a list, or
    /// a value a newer version wrote, kept as it was.
    AssistantReadings(std::collections::BTreeMap<String, serde_json::Value>),
```

and in the save match: `Self::AssistantReadings(file) => crate::util::save_json(path, file),`.

`src/app.rs` fields beside `table_lists`:

```rust
    /// The readings picked for the assistant, by connection id, from
    /// assistant_readings.json; an unsaved connection's live until quit.
    pub readings: crate::assistant::readings::Kept,
    /// The file's values this version cannot read.
    readings_unread: crate::assistant::readings::Unread,
```

loaded in `opened()` beside `load_table_lists`:

```rust
        let (readings, readings_unread) = crate::assistant::readings::from_file(
            crate::util::load_json(&dirs.assistant_readings_file()),
        );
```

and the methods, beside `save_table_lists`:

```rust
    /// The readings remembered for the connection `id`.
    pub fn readings_of(&self, id: &str) -> &[crate::assistant::readings::Reading] {
        self.readings.get(id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Remembers `reading` for the connection `id`, and saves.
    pub fn remember_reading(&mut self, id: &str, reading: crate::assistant::readings::Reading) {
        crate::assistant::readings::remember(self.readings.entry(id.to_owned()).or_default(), reading);
        self.save_readings();
    }

    /// Forgets the connection's reading of `phrase`, or all of them.
    pub fn forget_readings(&mut self, id: &str, phrase: Option<&str>) {
        let changed = match (self.readings.get_mut(id), phrase) {
            (Some(kept), Some(phrase)) => crate::assistant::readings::forget(kept, phrase),
            (Some(_), None) => self.readings.remove(id).is_some(),
            (None, _) => false,
        };
        if changed {
            self.save_readings();
        }
    }

    /// Saves the readings of saved connections, on the backend, with the
    /// values this version could not read as they were.
    fn save_readings(&mut self) {
        let saved: crate::assistant::readings::Kept = self
            .readings
            .iter()
            .filter(|(id, _)| self.connections.connections.iter().any(|c| c.id.0 == **id))
            .map(|(id, kept)| (id.clone(), kept.clone()))
            .collect();
        self.backend.send(Command::Save {
            path: self.dirs.assistant_readings_file(),
            file: StateFile::AssistantReadings(crate::assistant::readings::to_file(&saved, &self.readings_unread)),
        });
    }
```

At `src/app.rs:3696`, where a deleted connection's table list goes, add:

```rust
                    let unread = self.readings_unread.remove(&id.0).is_some();
                    if self.readings.remove(&id.0).is_some() || unread {
                        self.save_readings();
                    }
```

- [ ] **Step 4: Run the test**

Run: `$C test --locked --bin tabletist remembered_readings`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add -A crates/tabletist-core src && git commit -m "Keep remembered readings in assistant_readings.json per saved connection"
```

### Task 4: A question as a phase, and readings on every request

**Files:**
- Modify: `crates/tabletist-core/src/model.rs:7218` (`AskPhase`, its `Debug`), the `Action` enum (find `CopyAskPayload`)
- Modify: `crates/tabletist-core/src/backend/ask.rs` (`AskJob`, its `Debug`, `prepared`, the Log entry's result)
- Modify: `src/app/ask.rs` (`asked()` at :838, building `AskJob` at :612, the action arms near :407)

- [ ] **Step 1: Write the failing tests** in `src/ui/ask_tests.rs`, beside `suggest_flagged`, with a helper that answers with a question:

```rust
/// Asks and gets a question back: "published" reads two ways.
fn questioned(harness: &mut Harness) -> (ConnTabId, TabId) {
    let tab = harness.app.active_tab_id();
    let id = harness.app.workspace(tab).unwrap().active_tab.unwrap();
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    sql_mut(harness, tab, id).ask.as_mut().unwrap().line = "editions published this year".into();
    harness.app.apply(Action::SendAsk { tab, sql_tab: id });
    let (session, request) = last_ask(harness);
    let choice = |reading: &str| Choice { reading: reading.into(), note: "date".into() };
    let answered = AskAnswered {
        answer: Answer {
            sql: String::new(),
            says: String::new(),
            assumed: Vec::new(),
            changes_data: false,
            question: Some(Question {
                phrase: "published".into(),
                says: "\"Published\" could mean two columns. Which one?".into(),
                choices: vec![choice("book_editions.published_on"), choice("book_editions.created_at")],
            }),
            used: Used { tokens_in: 900, tokens_out: 40 },
        },
        sent: Sent::default(),
        took: Duration::from_millis(900),
    };
    harness.app.apply(Action::Backend(Event::Asked { session, request, result: Ok(answered) }));
    harness.settle();
    (tab, id)
}

#[test]
fn a_question_lands_nothing_in_the_script_and_waits_for_a_pick() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Postgres, "select 1;");
        let (tab, id) = questioned(&mut harness);
        let sql = sql(&harness, tab, id);
        assert_eq!(sql.text, "select 1;");
        assert!(sql.suggested().is_none());
        assert!(matches!(sql.ask.as_ref().unwrap().phase, AskPhase::Choosing { picked: 0, .. }), "{look:?}");
    }
}

#[test]
fn a_pick_is_remembered_and_the_request_goes_again_with_it() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Postgres, "select 1;");
        let (tab, id) = questioned(&mut harness);
        harness.app.apply(Action::ChooseNext { tab, sql_tab: id });
        harness.app.apply(Action::Choose { tab, sql_tab: id });
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        assert_eq!(harness.app.readings_of(&conn)[0].reading, "book_editions.created_at");
        let job = last_ask_job(&harness);
        assert_eq!(job.text, "editions published this year");
        assert_eq!(job.readings[0].phrase, "published");
        assert!(matches!(sql(&harness, tab, id).ask.as_ref().unwrap().phase, AskPhase::Waiting { .. }));
    }
}

#[test]
fn esc_drops_the_question_and_keeps_the_line() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Postgres, "select 1;");
        let (tab, id) = questioned(&mut harness);
        harness.app.apply(Action::DropQuestion { tab, sql_tab: id });
        let ask = sql(&harness, tab, id).ask.as_ref().unwrap();
        assert!(matches!(ask.phase, AskPhase::Typing));
        assert_eq!(ask.line, "editions published this year");
    }
}
```

`last_ask(harness)` is the `Command::Ask` search now inlined in `suggest_flagged`: move it into a helper returning `(session, request)`, and add `last_ask_job` returning the `AskJob` of the same command.

- [ ] **Step 2: Run them to see them fail**

Run: `$C test --locked --bin tabletist -- a_question_ a_pick_ esc_drops_the_question`
Expected: FAIL to compile.

- [ ] **Step 3: Implement the model.** In `AskPhase`:

```rust
    /// The assistant asked which reading a phrase means; `picked` is the
    /// choice the card points at.
    Choosing {
        question: crate::assistant::ask::Question,
        picked: usize,
    },
```

with `Self::Choosing { question, picked } => f.debug_struct("Choosing").field("question", question).field("picked", picked).finish(),` in its `Debug`. New `Action`s, beside `CopyAskPayload`:

```rust
    /// The question's next choice, or the one before.
    ChooseNext { tab: ConnTabId, sql_tab: TabId },
    ChoosePrevious { tab: ConnTabId, sql_tab: TabId },
    /// Picks the choice pointed at, or `at`: remembered, and the request
    /// sent again.
    Choose { tab: ConnTabId, sql_tab: TabId },
    ChooseAt { tab: ConnTabId, sql_tab: TabId, at: usize },
    /// Drops the question; the field keeps its line.
    DropQuestion { tab: ConnTabId, sql_tab: TabId },
    /// Forgets the reading of `phrase` for the tab's connection, or all
    /// of them.
    ForgetReadings { tab: ConnTabId, phrase: Option<String> },
```

List the new actions with `CopyAskPayload` in `src/app.rs:2800`'s arm.

- [ ] **Step 4: Implement the job.** `AskJob` gains `pub readings: Vec<Reading>,` (`Debug`: `.field("readings", &self.readings.len())`); `prepared` sets `readings: job.readings.clone()` on `Asked`. In `src/app/ask.rs:612`, `readings: self.readings_of(&workspace.conn_id.0).to_vec(),` (read it into a local before `workspace` is borrowed if the borrow checker asks). In `backend/ask.rs`'s Log entry (`fn entry`, :283), an `Ok` whose `answer.question.is_some()` takes the result `"question"` and `params["question"] = true`; its test beside the existing entry tests:

```rust
#[test]
fn a_question_is_a_log_row_of_its_own_result() {
    let entry = logged(Ok(answered_with_question()));
    assert_eq!(entry.result, "question");
    assert_eq!(entry.params["question"], true);
}
```

(take `logged` and the answered fixture from the existing entry tests there).

- [ ] **Step 5: Implement the app.** In `asked()` (:838), before the empty-SQL arm:

```rust
            Ok(answered) if answered.answer.question.is_some() => AskPhase::Choosing {
                question: answered.answer.question.expect("checked"),
                picked: 0,
            },
```

The arms, beside `Action::CopyAskPayload` at :407:

```rust
            Action::ChooseNext { tab, sql_tab } => self.move_choice(tab, sql_tab, 1),
            Action::ChoosePrevious { tab, sql_tab } => self.move_choice(tab, sql_tab, -1),
            Action::Choose { tab, sql_tab } => self.choose(tab, sql_tab, None),
            Action::ChooseAt { tab, sql_tab, at } => self.choose(tab, sql_tab, Some(at)),
            Action::DropQuestion { tab, sql_tab } => self.drop_question(tab, sql_tab),
            Action::ForgetReadings { tab, phrase } => {
                if let Some(conn) = self.workspace(tab).map(|w| w.conn_id.0.clone()) {
                    self.forget_readings(&conn, phrase.as_deref());
                }
            }
```

and the methods:

```rust
    /// Points the question's card `by` choices on, wrapping.
    fn move_choice(&mut self, tab: ConnTabId, id: TabId, by: isize) {
        let Some(Ask { phase: AskPhase::Choosing { question, picked }, .. }) =
            self.workspace_mut(tab).and_then(|w| w.sql_tab_mut(id)).and_then(|s| s.ask.as_mut())
        else {
            return;
        };
        let n = question.choices.len() as isize;
        *picked = (*picked as isize + by).rem_euclid(n) as usize;
    }

    /// Remembers the choice `at` (else the one pointed at) for the
    /// connection, and sends the field's line again.
    fn choose(&mut self, tab: ConnTabId, id: TabId, at: Option<usize>) {
        let Some(workspace) = self.workspace(tab) else { return };
        let conn = workspace.conn_id.0.clone();
        let Some(Ask { phase: AskPhase::Choosing { question, picked }, .. }) =
            workspace.sql_tab(id).and_then(|s| s.ask.as_ref())
        else {
            return;
        };
        let Some(choice) = question.choices.get(at.unwrap_or(*picked)) else { return };
        let reading = Reading { phrase: question.phrase.clone(), reading: choice.reading.clone() };
        self.remember_reading(&conn, reading);
        self.apply(Action::SendAsk { tab, sql_tab: id });
    }

    /// Drops the question: the field is the person's again, with its line.
    fn drop_question(&mut self, tab: ConnTabId, id: TabId) {
        if let Some(ask) = self.workspace_mut(tab).and_then(|w| w.sql_tab_mut(id)).and_then(|s| s.ask.as_mut()) {
            if matches!(ask.phase, AskPhase::Choosing { .. }) {
                ask.phase = AskPhase::Typing;
                ask.focus = true;
            }
        }
    }
```

Check that `SendAsk` sends from `AskPhase::Choosing` (it may check for `Typing`; allow `Choosing` there too).

- [ ] **Step 6: Run the tests**

Run: `$C test --locked --bin tabletist -- a_question_ a_pick_ esc_drops_the_question && $C test --locked -p tabletist-core backend::ask`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add -A crates/tabletist-core src && git commit -m "Show an assistant's question as a phase, remember the pick and ask again"
```

### Task 5: Keys

**Files:**
- Modify: `crates/tabletist-core/src/keymap.rs` (`When` at :219, the `C` commands, the bindings beside `WhatIsSent` at :3060)
- Modify: `src/ui/keys.rs` (a `choice_card_keys` beside `sent_card_keys` at :2100; `f` in `sent_card_keys`)

- [ ] **Step 1: Write the failing tests** in `src/ui/ask_tests.rs`:

```rust
#[test]
fn arrows_and_enter_pick_in_classic_and_j_k_enter_in_omarchy() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Postgres, "select 1;");
        let (tab, id) = questioned(&mut harness);
        let down = match look { Look::Terminal => Key::J, _ => Key::ArrowDown };
        harness.key_press(down);
        harness.settle();
        assert!(matches!(sql(&harness, tab, id).ask.as_ref().unwrap().phase, AskPhase::Choosing { picked: 1, .. }), "{look:?}");
        harness.key_press(Key::Enter);
        harness.settle();
        let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
        assert_eq!(harness.app.readings_of(&conn)[0].reading, "book_editions.created_at", "{look:?}");
    }
}

#[test]
fn esc_on_the_question_drops_it_in_both_looks() {
    for look in looks() {
        let (mut harness, _, _) = editor(look, Driver::Postgres, "select 1;");
        let (tab, id) = questioned(&mut harness);
        harness.key_press(Key::Escape);
        harness.settle();
        assert!(matches!(sql(&harness, tab, id).ask.as_ref().unwrap().phase, AskPhase::Typing), "{look:?}");
    }
}

#[test]
fn f_on_omarchys_sent_card_forgets_the_connections_readings() {
    let (mut harness, _, _) = editor(Look::Terminal, Driver::Postgres, "select 1;");
    let (tab, id) = questioned(&mut harness);
    harness.key_press(Key::Enter);
    // the answer to the second request is not needed: open the card over the line
    harness.app.apply(Action::WhatIsSent { tab, sql_tab: id });
    show_sent_card(&mut harness, tab, id);
    harness.type_text("f");
    harness.settle();
    let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
    assert!(harness.app.readings_of(&conn).is_empty());
}
```

`show_sent_card` is the step the 1c tests use to bring the card to `WhatIsSent::Shown` (find it with `grep -n "Shown" src/ui/ask_tests.rs`); reuse it, do not write a second one. Use the harness's own key and text helpers as the neighbouring tests do (`ask_key`, `vim_mode`); the names above stand for them.

- [ ] **Step 2: Run them to see them fail**

Run: `$C test --locked --bin tabletist -- arrows_and_enter_pick esc_on_the_question f_on_omarchys_sent_card`
Expected: FAIL.

- [ ] **Step 3: Bind the keys.** `When::Choosing` after `SentCard`:

```rust
    /// The assistant's question shows, and its card has the keyboard.
    Choosing,
```

Commands `ChooseNext`, `ChoosePrevious`, `Choose`, `DropQuestion`, `ForgetReadings`, with descriptions "Next reading", "Previous reading", "Pick the reading", "Drop the question", "Forget remembered readings". Bindings beside `WhatIsSent`:

```rust
        // The assistant's question: the card holds the keyboard, as the
        // card of what is sent does, so Omarchy's j and k are its own and
        // not vim's.
        bind(C::ChooseNext, SQL_EDITOR, keys(&[k("down")]), keys(&[k("j"), k("down")])).when(When::Choosing),
        bind(C::ChoosePrevious, SQL_EDITOR, keys(&[k("up")]), keys(&[k("k"), k("up")])).when(When::Choosing),
        bind(C::Choose, SQL_EDITOR, keys(&[k("enter")]), keys(&[k("enter")])).when(When::Choosing),
        bind(C::DropQuestion, SQL_EDITOR, keys(&[k("esc")]), keys(&[k("esc")])).when(When::Choosing),
        // Omarchy's card of what is sent: `f` forgets the connection's
        // remembered readings.
        bind(C::ForgetReadings, PROMPT, NONE, keys(&[k("f")])).when(When::SentCard),
```

Follow the formatting `cargo fmt` gives. In `src/ui/keys.rs`, where `When::SentCard` is decided for the field, decide `When::Choosing` while `ask.phase` is `Choosing`, and turn its four commands into the `Action`s of Task 4; in `sent_card_keys` add `Command::ForgetReadings` to the card's letters and push `Action::ForgetReadings { tab, phrase: None }` for it. Refine on the card stays AskAi (`cmd+k` / `ctrl+k`): while `Choosing`, `open_ask` puts the phase back to `Typing` with the line as it is.

- [ ] **Step 4: Run the tests, and the keymap's own**

Run: `$C test --locked --bin tabletist -- arrows_and_enter_pick esc_on_the_question f_on_omarchys_sent_card keyboard && $C test --locked -p tabletist-core keymap`
Expected: PASS (the keymap's no-clash tests included).

- [ ] **Step 5: Commit**

```bash
git add -A crates/tabletist-core src && git commit -m "Choose a reading with arrows or j/k and Enter; f forgets readings on Omarchy's card"
```

### Task 6: The classic look

**Files:**
- Modify: `src/ui/ask.rs` (`choice_card` beside `card` at :1443; `chip` at :1498; the What is sent list at :1261-1300)

- [ ] **Step 1: Write the failing tests** in `src/ui/ask_tests.rs`, using the kittest queries the neighbouring classic tests use (`harness.get_by_label`, `query_by_label`):

```rust
#[test]
fn the_classic_question_shows_its_choices_and_buttons() {
    let (mut harness, _, _) = editor(Look::Classic, Driver::Postgres, "select 1;");
    questioned(&mut harness);
    harness.get_by_label("book_editions.published_on");
    harness.get_by_label("book_editions.created_at");
    harness.get_by_label("Continue");
    harness.get_by_label("Discard");
}

#[test]
fn clicking_a_choice_picks_it() {
    let (mut harness, _, _) = editor(Look::Classic, Driver::Postgres, "select 1;");
    let (tab, _) = questioned(&mut harness);
    harness.get_by_label("book_editions.created_at").click();
    harness.settle();
    let conn = harness.app.workspace(tab).unwrap().conn_id.0.clone();
    assert_eq!(harness.app.readings_of(&conn)[0].reading, "book_editions.created_at");
}

#[test]
fn a_remembered_chip_is_marked_and_its_cross_forgets_it() {
    let (mut harness, _, _) = editor(Look::Classic, Driver::Postgres, "select 1;");
    let conn = harness.app.workspaces().next().unwrap().conn_id.0.clone();
    harness.app.remember_reading(&conn, Reading { phrase: "published".into(), reading: "book_editions.published_on".into() });
    suggest_assuming(&mut harness, "select 2;", "published", "published_on");
    harness.get_by_label("Forget this reading").click();
    harness.settle();
    assert!(harness.app.readings_of(&conn).is_empty());
}
```

`suggest_assuming` is `suggest_flagged` with one `Assumed { phrase, reading, guess: false }`: add the parameter to the helper rather than copying it.

- [ ] **Step 2: Run them to see them fail**

Run: `$C test --locked --bin tabletist -- the_classic_question clicking_a_choice a_remembered_chip`
Expected: FAIL.

- [ ] **Step 3: Implement.** `choice_card(ui, paint, question, picked, connection, skin) -> Option<Action>` in the frame `card` uses (accent-faint fill, 1px edge, padding 14/12), shown where `card` is while the phase is `Choosing`:
  - the question's words (`for_display(&question.says)`) in body text, its first sentence bold as drawn;
  - one row per choice, 30 px high: a radio (`Components` › radio, checked on `picked`), the reading in `TextRole::Mono`, the note right-aligned in `TextRole::Secondary`, dim; the row's whole rect is the click target, labelled with the reading, and pushes `Action::ChooseAt`;
  - a row of buttons as `buttons()` draws them: **Continue** (primary, the `Choose` key's hint), **Refine…** (the `AskAi` key's hint, pushes `Action::RefineAi`), then right-aligned "Remembered for {connection}" in `TextRole::Secondary` dim and **Discard** (quiet, the `DropQuestion` key's hint).

  `{connection}` is the workspace's name and environment as the header shows them, "Bookshop · dev".

  In `chip`, an assumption whose phrase matches a remembered reading (`readings::same`) takes `palette.accent_soft` for its fill, gains " · remembered" after its words, and ends in a 10 px × button labelled "Forget this reading" with the tooltip "Forget this reading for {connection}", pushing `Action::ForgetReadings { tab, phrase: Some(phrase) }`. Pass the connection's readings down through `card`'s arguments; the view does not reach for `App`.

  In the What is sent list, after "Names of {n} other tables": when the connection has readings, a `✓` row "Remembered readings: {n}" (`ngettext`) with a "Forget" link at its end pushing `Action::ForgetReadings { tab, phrase: None }`.

- [ ] **Step 4: Run the tests**

Run: `$C test --locked --bin tabletist -- the_classic_question clicking_a_choice a_remembered_chip`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/ui/ask.rs src/ui/ask_tests.rs && git commit -m "Draw the assistant's question, remembered chips and the readings line in the classic look"
```

### Task 7: The Omarchy look

**Files:**
- Modify: `src/ui/ask.rs` (`terminal_choice_card` beside `terminal_card` at :2365; `block_keys` at :1734; the `sent:` line at :2423; `terminal_sent_card` at :1902)

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn omarchys_question_card_lists_the_choices_and_its_keys() {
    let (mut harness, _, _) = editor(Look::Terminal, Driver::Postgres, "select 1;");
    questioned(&mut harness);
    harness.get_by_label("book_editions.published_on");
    harness.get_by_label("choose");
    harness.get_by_label("continue");
    harness.get_by_label("drop");
}

#[test]
fn omarchys_card_says_how_many_readings_went() {
    let (mut harness, _, _) = editor(Look::Terminal, Driver::Postgres, "select 1;");
    let conn = harness.app.workspaces().next().unwrap().conn_id.0.clone();
    harness.app.remember_reading(&conn, Reading { phrase: "published".into(), reading: "book_editions.published_on".into() });
    suggest_assuming(&mut harness, "select 2;", "published", "published_on");
    assert!(harness.query_by_label_contains("1 remembered reading").is_some());
    assert!(harness.query_by_label_contains("· remembered").is_some());
}
```

(Use whichever label query the Omarchy tests in this file already use for partial text.)

- [ ] **Step 2: Run them to see them fail**

Run: `$C test --locked --bin tabletist -- omarchys_question_card omarchys_card_says`
Expected: FAIL.

- [ ] **Step 3: Implement.** `terminal_choice_card`, drawn over the `ask>` line while `Choosing`, as `terminal_sent_card` is: an accent-bordered panel on the sunken fill with the question's words (as written, not lower-cased: they are the assistant's), one line per choice (`▌` and the selected fill on `picked`; the reading, two spaces, the note dim), then "the pick is remembered for {connection}" dim. Above the `ask>` line a key row as `block_keys` draws it: `j/k choose`, `enter continue`, `ctrl+k refine`, `esc drop`, each key from the keymap. In `terminal_card`, an assumption whose phrase is remembered ends in " · remembered" in the accent colour. The `sent:` line gains ", {n} remembered reading(s)" (`ngettext`) when there are any. `terminal_sent_card` gains the line "+ remembered readings: {n}" and the key "f forget readings" while there are any.

- [ ] **Step 4: Run the tests**

Run: `$C test --locked --bin tabletist omarchys_`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/ui/ask.rs src/ui/ask_tests.rs && git commit -m "Draw the assistant's question and remembered readings in the Omarchy look"
```

### Task 8: Strings, pages, canvas

**Files:**
- Modify: `assets/i18n/tabletist.pot`, `assets/i18n/ru.po`, `assets/i18n/pt-BR.po`
- Modify: `docs/src/content/docs/sql-editor.md` (the Ask section, after "Refine"), `docs/src/content/docs/keyboard-shortcuts.md`

- [ ] **Step 1:** Run `assets/i18n/update.sh`. Translate every new msgid in `ru.po` and `pt-BR.po` (no fuzzy entries left): "Continue", "Remembered for {connection}", "Forget this reading", "Forget this reading for {connection}", "· remembered", "Remembered readings: {n}" (both forms; Russian three), "Forget", "the pick is remembered for {connection}", "choose", "continue", "drop", "forget readings", "+ remembered readings: {n}", ", {n} remembered reading", and the keymap's five descriptions.

- [ ] **Step 2:** In `sql-editor.md`, a "When the assistant asks" subsection: the question, picking with ↑↓ / j k and Enter, that the pick is remembered for the connection and sent with its later requests, where it shows ("remembered" chip, What is sent?), and how to forget it (× on the chip, Forget in What is sent?, Omarchy `f`). In `keyboard-shortcuts.md`, the five commands in the SQL editor's table. Run `cd docs && npm run check`.

- [ ] **Step 3:** Run the four checks. Expected: all pass except the known Redis probe.

- [ ] **Step 4:** Compare the build with `MacAiRun2` and `OmarchyAiRun2` panels 1-2 by running the app on the Bookshop demo database (screenshots stay local). Where the build differs, redraw the board to the build and list it in the PR as a departure.

- [ ] **Step 5: Commit**

```bash
git add -A assets/i18n docs && git commit -m "Translate and document the assistant's question and remembered readings"
```

### Task 9: The PR

- [ ] Push the branch and open the PR "AI assistant 2a: needs a choice". Its description: what it builds, the departures above (numbered, each for a yes), the canvas version that matches it, and what waits for 2b and 2c. No attribution lines.
