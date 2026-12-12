# AI assistant 1b: Ask in the SQL editor — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** ⌘K (Omarchy `ctrl+k`) in the SQL editor opens a one-line field; the request and the schema of the tables it names go to the provider; the answer lands as a green block under the script that Tab accepts, ⌘↩ accepts and runs, and Esc discards.

**Architecture:** A pure payload builder and a pure provider call (`POST /v1/messages`, structured output) live in `tabletist-core::assistant`. A session command (`Command::Ask`) describes the chosen tables on the tab's own connection, applies the hidden and masked rules, reads the key and makes the call on the blocking pool. The UI keeps an `Ask` and a `Suggestion` on the `SqlTab`; the suggestion's SQL is real text in the script, with its byte range remembered.

**Tech Stack:** Rust 1.98, egui, `ureq` 3.4, `serde_json`, the session backend, `tabletist_db::agent::hidden::Hidden`.

**Spec:** `docs/superpowers/specs/2026-12-11-ai-assistant-design.md`, run 1, second PR. The first PR (#445, the key and Settings) is merged.

**Boards:** `MacAiAsk`, `MacAiAskDark`, state 1 of `MacAiStates`, panel 1 of `OmarchyAi`, panel 1 of `OmarchyAiStates` (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6). Read the board before drawing anything; take control states from the Components artboards.

---

## Before you start

- `cargo` is `~/.cargo/bin/cargo`. `$C` below means `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`. Never build in `/tmp`.
- zsh: write `${VAR}:x`, never name a variable `path`, chain commit steps with `&&`.
- Commits are signed through 1Password. "agent refused operation" means it is locked: stage, say so, wait. No attribution lines.
- The four checks (AGENTS.md): `$C fmt --all --check`, `$C clippy --locked --workspace --all-targets -- -D warnings`, `$C test --locked --workspace --all-targets --no-fail-fast` (the Redis probe test fails here on Valkey; known), `RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps`. Then `assets/i18n/update.sh` and `cd docs && npm run check`.
- No test calls the real provider. No design or pixel checks. Screenshots stay local.
- The API key is never logged, `Debug`-printed or written to a file. The request text and the SQL are not `Debug`-printed either (`SqlTab` hand-writes `Debug` for that reason; do the same for every new type that holds them).
- Nothing decides by a statement's name. The answer carries the assistant's own `changes_data` flag; it only switches a button off.
- Terminal-look strings are lower-case in source.

## What this PR builds, and what waits

Built: the Ask field in both looks, the toolbar's Ask button, the not-set-up state, the Context line (read-only list of tables), the request, the green block with its sentence and assumptions, Accept, Accept and run, Discard, the footer's facts, each error's sentence, cancel with Esc.

Waits for the next PR (1c): "What is sent?" with "Copy full payload", "+ table", Refine…, and the Log rows. Waits for run 2: "Needs a choice", Preview rows, the retry. Not in any run yet: the right-hand "Assistant · this tab only" panel, and "▾"/`[c] change` on an assumption.

## Departures and choices, each needs Igor's yes in the PR

1. **The names of the schema's tables go with every request** (up to 200, hidden ones left out), beside the full columns of the tables the request and the script name. Without them "covers per publisher" finds nothing unless a table is spelled exactly. The Context line says "+ N table names".
2. **This PR ships Ask without its Log rows and without "What is sent?"**; both come in 1c. Until then the Context line and the footer are the only account of what was sent.
3. **"Accept and run" is off when the answer's `changes_data` flag is set**, already in this PR; "Preview rows" comes in run 2.
4. **Typing in the script while a block shows accepts it**: the block becomes ordinary text. The boards do not say.
5. **Omarchy:** the `ask>` line is the last row of the editor pane, as drawn. `ctrl+k` while a block shows does nothing until Refine exists.
6. **Request settings:** `max_tokens` 8000, no `effort`, no `thinking` key, a 120 s timeout. The model is `ai.model`, or `DEFAULT_MODEL`.

## File structure

| File | What it holds |
|---|---|
| `crates/tabletist-core/src/assistant/context.rs` (create) | `tables()`: which tables a request and a script name |
| `crates/tabletist-core/src/assistant/payload.rs` (create) | `Table`, `Sent`, `schema()`: the schema text after the hidden and masked rules |
| `crates/tabletist-core/src/assistant/ask.rs` (create) | `Asked`, `Answer`, `Assumed`, `Used`, `AskFailed`, `ask()`: the provider call |
| `crates/tabletist-core/src/assistant.rs` (modify) | `pub mod context; pub mod payload; pub mod ask;` |
| `crates/tabletist-core/src/backend/ask.rs` (create) | the session handler for `Command::Ask` |
| `crates/tabletist-core/src/backend.rs` (modify) | `Command::Ask`, `Event::Asked`, their arms |
| `crates/tabletist-core/src/model.rs` (modify) | `Ask`, `AskPhase`, `Suggestion` on `SqlTab`; six `Action`s |
| `crates/tabletist-core/src/keymap.rs` (modify) | the four commands lose `.reserved()` |
| `src/app/ask.rs` (create) | the actions and the event |
| `src/ui/ask.rs` (create) | the field, the card, the block's paint, both looks |
| `src/ui/sql_editor.rs`, `src/ui/sql_text.rs`, `src/ui/keys.rs` (modify) | the button, the block's rows, the gated keys |
| `src/ui/ask_tests.rs` (create) | both looks' tests |
| `docs/src/content/docs/sql-editor.md`, `keyboard-shortcuts.md`, `omarchy-keys.md` (modify) | the pages |

---

### Task 1: Which tables a request names

**Files:** Create `crates/tabletist-core/src/assistant/context.rs`; modify `assistant.rs`.

- [ ] **Step 1: Write the failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn object(schema: &str, name: &str) -> ObjectRef {
        ObjectRef { schema: schema.into(), name: name.into() }
    }

    #[test]
    fn a_table_named_in_the_request_or_the_script_is_chosen_once_in_order() {
        let known = [object("public", "publishers"), object("public", "book_covers"), object("public", "orders")];
        let chosen = tables(
            "covers per Publishers, most first",
            "select * from book_covers; select 1 from publishers",
            &known,
        );
        assert_eq!(chosen, [object("public", "publishers"), object("public", "book_covers")]);
    }

    #[test]
    fn a_word_inside_another_word_names_nothing() {
        let known = [object("public", "order")];
        assert!(tables("reorder the borders", "", &known).is_empty());
    }

    #[test]
    fn a_schema_before_a_dot_picks_that_schemas_table() {
        let known = [object("public", "users"), object("audit", "users")];
        assert_eq!(tables("", "select * from audit.users", &known), [object("audit", "users")]);
    }

    #[test]
    fn no_more_than_the_limit_are_chosen() {
        let known: Vec<_> = (0..40).map(|n| object("public", &format!("t{n}"))).collect();
        let request: String = (0..40).map(|n| format!("t{n} ")).collect();
        assert_eq!(tables(&request, "", &known).len(), MAX_TABLES);
    }
}
```

- [ ] **Step 2: Run** `$C test -p tabletist-core assistant::context` — expected: does not compile (`tables` not found).

- [ ] **Step 3: Implement**

```rust
//! Which tables an Ask request is about: the ones its words name.

use tabletist_db::ObjectRef;

/// The most tables whose columns go with one request.
pub const MAX_TABLES: usize = 20;

/// The tables of `known` that the request or the script names, the
/// request's first, each once, in the order they are first named. A name
/// matches as a whole word, whatever its case; `schema.name` picks that
/// schema's table, and a bare name picks every known table of that name.
pub fn tables(request: &str, script: &str, known: &[ObjectRef]) -> Vec<ObjectRef> {
    let mut chosen: Vec<ObjectRef> = Vec::new();
    for text in [request, script] {
        let words = words(text);
        for (at, word) in words.iter().enumerate() {
            let schema = (at > 0 && words[at - 1].dotted).then(|| words[at - 1].text.as_str());
            for object in known {
                let named = object.name.eq_ignore_ascii_case(&word.text)
                    && schema.is_none_or(|schema| object.schema.eq_ignore_ascii_case(schema));
                if named && !chosen.contains(object) && chosen.len() < MAX_TABLES {
                    chosen.push(object.clone());
                }
            }
        }
    }
    chosen
}

struct Word {
    text: String,
    /// A dot follows the word at once.
    dotted: bool,
}

fn words(text: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut word = String::new();
    for ch in text.chars().chain([' ']) {
        if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
        } else if !word.is_empty() {
            words.push(Word { text: std::mem::take(&mut word), dotted: ch == '.' });
        }
    }
    words
}
```

The third test needs a bare `users` after `audit.` not to also pick `public.users`: it does not, because the word after a dotted word is matched with its schema.

- [ ] **Step 4: Run the tests** — expected: 4 pass.
- [ ] **Step 5: Commit** `git add crates/tabletist-core/src/assistant.rs crates/tabletist-core/src/assistant/context.rs && git commit -m "Choose the tables an Ask request names"`

---

### Task 2: The schema text, after the hidden and masked rules

**Files:** Create `crates/tabletist-core/src/assistant/payload.rs`.

Read first: `crates/tabletist-mcp/src/tools/schema.rs:328-420` (how `describe_schema` writes a table and uses `hidden.hides` / `hidden.masks`) and the tests in `crates/tabletist-db/src/agent/hidden.rs` (how a `Hidden` is built for a test with `Hidden::of`). Build the test's `Hidden` the same way; add a small `#[cfg(test)]` helper `hidden(tables: Tables, masked: &[&str]) -> Hidden` in this file.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_hidden_table_is_left_out_of_the_names_and_of_the_tables() {
    let hidden = hidden(Tables::AllExcept(vec!["customers".parse().unwrap()]), &[]);
    let sent = schema(
        &Server { engine: "PostgreSQL", version: Some("17.2"), home: "public" },
        &[object("public", "orders"), object("public", "customers")],
        &[table("public", "orders", &[("id", "bigint")]), table("public", "customers", &[("email", "text")])],
        &hidden,
    );
    assert!(!sent.text.contains("customers"), "{}", sent.text);
    assert_eq!(sent.tables, [object("public", "orders")]);
    assert_eq!(sent.left_out, [object("public", "customers")]);
}

#[test]
fn a_masked_column_goes_as_name_and_type_only() {
    let hidden = hidden(Tables::All, &["orders.email"]);
    let mut orders = table("public", "orders", &[("id", "bigint"), ("email", "text")]);
    orders.structure.columns[1].default = Some("'nobody@example.com'".into());
    orders.structure.columns[1].allowed_values = Some(vec!["a@example.com".into()]);
    orders.structure.columns[1].comment = Some("the buyer".into());
    let sent = schema(&server(), &[], &[orders], &hidden);
    assert!(sent.text.contains("  email text masked\n"), "{}", sent.text);
    assert!(!sent.text.contains("example.com"), "{}", sent.text);
    assert!(!sent.text.contains("the buyer"), "{}", sent.text);
    assert_eq!(sent.masked, ["orders.email"]);
}

#[test]
fn a_table_is_written_with_its_keys() {
    let mut covers = table("public", "book_covers", &[("id", "bigint"), ("publisher_id", "bigint")]);
    covers.structure.primary_key = vec!["id".into()];
    covers.structure.foreign_keys = vec![foreign("publisher_id", "public", "publishers", "id")];
    let sent = schema(&server(), &[object("public", "book_covers")], &[covers], &hidden(Tables::All, &[]));
    assert_eq!(
        sent.text,
        "engine: PostgreSQL 17.2\nschema: public\ntable names: book_covers\n\n\
         table public.book_covers\n  id bigint not null\n  publisher_id bigint not null\n\
         \x20 primary key (id)\n  foreign key (publisher_id) -> public.publishers (id)\n"
    );
}

#[test]
fn a_foreign_key_to_a_hidden_table_is_left_out() { /* as above with publishers hidden: no "foreign key" line */ }

#[test]
fn no_more_than_the_limit_of_names_goes() { /* 300 listed -> 200 names and "… and 100 more" */ }
```

Write the two commented tests in full, to the same pattern; `table`, `foreign`, `object` and `server` are test helpers in this module.

- [ ] **Step 2: Run** `$C test -p tabletist-core assistant::payload` — expected: does not compile.

- [ ] **Step 3: Implement**

```rust
//! The schema an Ask request sends: plain text, built in one place so the
//! hidden and masked rules that bind agents bind the assistant too.

use tabletist_db::agent::hidden::Hidden;
use tabletist_db::{ObjectKind, ObjectRef, Structure};

/// The most table names listed with one request.
pub const MAX_NAMES: usize = 200;

pub struct Server<'a> {
    /// The engine's name as the person reads it: "PostgreSQL", "MariaDB".
    pub engine: &'a str,
    pub version: Option<&'a str>,
    /// The schema bare names are read in.
    pub home: &'a str,
}

pub struct Table {
    pub object: ObjectRef,
    pub kind: ObjectKind,
    pub structure: Structure,
}

/// What a request sends of the schema, and what it left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    pub text: String,
    /// The tables whose columns went.
    pub tables: Vec<ObjectRef>,
    /// How many table names went beside them.
    pub names: usize,
    /// Tables asked for and hidden from agents.
    pub left_out: Vec<ObjectRef>,
    /// Masked columns that went as name and type, as `table.column`.
    pub masked: Vec<String>,
}

pub fn schema(server: &Server<'_>, listed: &[ObjectRef], tables: &[Table], hidden: &Hidden) -> Sent
```

The body, in order: the `engine:` line (the version only when known), `schema:`, `table names:` (the listed names that `hidden.hides(schema, name)` does not hide, the home schema's bare and the others as `schema.name`, at most `MAX_NAMES`, then `… and N more`), a blank line, and per table not hidden: `table schema.name` (`view` or `materialized view` by `kind`), one line per column `  name type[ not null][ masked]`, for an unmasked column ` default <default>` and ` values (<a>, <b>)` when it has them and ` -- <comment>` last, then `  primary key (...)` and one `  foreign key (...) -> schema.table (...)` per key whose target is not hidden. A column is masked when `hidden.masks(Some(schema), table, column).is_some()`. A hidden table goes to `left_out`.

- [ ] **Step 4: Run the tests** — expected: 5 pass.
- [ ] **Step 5: Commit** `git commit -m "Build the schema an Ask request sends, with the hidden and masked rules"`

---

### Task 3: The provider call

**Files:** Create `crates/tabletist-core/src/assistant/ask.rs`.

The request shape is from the provider's documentation as read on 2026-12-12 (Messages API, structured outputs, prompt caching). Reuse `provider::{API, VERSION, Failed}` and copy how `provider::models` builds its agent, caps the body and maps statuses; lift what both share into private helpers in `provider.rs` rather than writing it twice. Tests use `crate::update::check::tests::serve_once`, as `provider.rs` does.

- [ ] **Step 1: Write the failing tests** (each serves one canned response and reads the request back)

```rust
#[test]
fn the_request_carries_the_schema_cached_and_asks_for_the_answers_shape() {
    let (url, served) = serve_once(ok(&said(r#"{"sql":"select 1","says":"One.","assumed":[],"changes_data":false}"#)), Duration::ZERO);
    let answer = ask(&base(&url), "sk-test", &asked(), TIMEOUT).unwrap();
    assert_eq!(answer.sql, "select 1");
    let request = served.join().unwrap().join("\n");
    assert!(request.contains("POST /v1/messages"), "{request}");
    assert!(request.contains("x-api-key: sk-test"), "{request}");
    let body: serde_json::Value = serde_json::from_str(request.rsplit("\n\n").next().unwrap()).unwrap();
    assert_eq!(body["model"], "claude-opus-5-5");
    assert_eq!(body["max_tokens"], 8000);
    assert_eq!(body["system"][1]["text"], "engine: SQLite\n");
    assert_eq!(body["system"][1]["cache_control"]["type"], "ephemeral");
    assert_eq!(body["messages"][0]["content"], "Script:\nselect 2\n\nRequest: one row");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    assert_eq!(body["output_config"]["format"]["schema"]["additionalProperties"], false);
    assert!(body.get("thinking").is_none() && body.get("temperature").is_none());
}

#[test] fn the_text_block_is_read_past_a_thinking_block() { /* content: [thinking, text] */ }
#[test] fn the_tokens_in_count_what_was_cached_too() { /* usage 10 + cache_read 900 + cache_creation 5 = 915 in, 40 out */ }
#[test] fn a_refusal_is_not_an_error_of_the_wire() { /* stop_reason "refusal" -> Err(AskFailed::Declined) */ }
#[test] fn an_answer_cut_at_the_limit_is_told_apart() { /* stop_reason "max_tokens" -> Err(AskFailed::CutOff) */ }
#[test] fn an_answer_that_is_not_the_asked_shape_is_unreadable() { /* text "hello" -> Err(AskFailed::Shape) */ }
#[test] fn a_429_names_the_rate_limit_with_what_the_provider_said() { /* -> Err(AskFailed::Provider(Failed::Status { status: 429, said: Some(..) })) */ }
#[test] fn a_401_is_a_refused_key() { /* -> Err(AskFailed::Provider(Failed::Refused { .. })) */ }
#[test] fn nothing_listening_is_unreachable() { /* NOTHING -> Provider(Failed::Unreachable) */ }
#[test] fn an_empty_key_sends_nothing() { /* as provider::models' test */ }
```

Write every commented test in full. `said(json)` wraps the JSON as `{"content":[{"type":"text","text":<json string>}],"stop_reason":"end_turn","usage":{"input_tokens":10,"output_tokens":40}}`. If `serve_once` returns only the head lines and not the body, extend it to return the body as the last element and adjust its other callers.

- [ ] **Step 2: Run** `$C test -p tabletist-core assistant::ask` — expected: does not compile.

- [ ] **Step 3: Implement**

```rust
pub const TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_TOKENS: u32 = 8000;

/// One request. `Debug` is written by hand and prints no text.
pub struct Asked {
    pub model: String,
    /// `payload::Sent::text`.
    pub schema: String,
    /// The SQL dialect's name, for the instructions.
    pub dialect: &'static str,
    pub script: String,
    pub request: String,
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Assumed {
    /// The words of the request that were read.
    pub phrase: String,
    /// What they were read as.
    pub reading: String,
    /// Whether the reading rests on a value the assistant could not know.
    pub guess: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Answer {
    /// Empty when the assistant could not write a statement.
    pub sql: String,
    pub says: String,
    pub assumed: Vec<Assumed>,
    /// The assistant's own flag. It switches a button off and nothing else.
    pub changes_data: bool,
    pub used: Used,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used { pub tokens_in: u64, pub tokens_out: u64 }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskFailed {
    Provider(Failed),
    /// `stop_reason: "refusal"`.
    Declined,
    /// `stop_reason: "max_tokens"`.
    CutOff,
    /// A 200 whose text is not the asked shape.
    Shape,
}

pub fn ask(base: &str, key: &str, asked: &Asked, timeout: Duration) -> Result<Answer, AskFailed>
```

The body sent:

```json
{
  "model": "<asked.model>",
  "max_tokens": 8000,
  "system": [
    {"type": "text", "text": "<INSTRUCTIONS with the dialect>"},
    {"type": "text", "text": "<asked.schema>", "cache_control": {"type": "ephemeral"}}
  ],
  "messages": [{"role": "user", "content": "Script:\n<script>\n\nRequest: <request>"}],
  "output_config": {"format": {"type": "json_schema", "schema": {
    "type": "object",
    "properties": {
      "sql": {"type": "string"},
      "says": {"type": "string"},
      "assumed": {"type": "array", "items": {
        "type": "object",
        "properties": {"phrase": {"type": "string"}, "reading": {"type": "string"}, "guess": {"type": "boolean"}},
        "required": ["phrase", "reading", "guess"],
        "additionalProperties": false}},
      "changes_data": {"type": "boolean"}
    },
    "required": ["sql", "says", "assumed", "changes_data"],
    "additionalProperties": false}}}
}
```

Build it with `serde_json::json!`. With an empty script the user message is `Request: <request>` alone. Headers: `content-type: application/json`, `x-api-key`, `anthropic-version: VERSION`; no beta header. Read the answer as: status first (as `models` does), then `stop_reason` (`refusal` → `Declined`, `max_tokens` → `CutOff`), then the first content block of `type: "text"`, its `text` parsed as the shape (`Shape` on any failure, and on no text block). `tokens_in` is `input_tokens + cache_creation_input_tokens + cache_read_input_tokens`, each 0 when absent.

`INSTRUCTIONS` (one constant; `{dialect}` replaced):

```text
You write SQL for a person working in a database client. The schema below is everything known about their database: no rows and no values were sent to you.

Write one {dialect} statement that answers the request, using only the tables and columns in the schema. Put it in "sql", formatted over several lines, ending with a semicolon. If the request cannot be answered from this schema, leave "sql" empty and say why in "says".

In "says", say in one sentence what the statement does. In "assumed", list each reading of the request that the person might want to check: the words you read ("phrase") and what you read them as ("reading"). Set "guess" when the reading depends on a value stored in the data, such as a status or a kind, since you cannot see values.

Set "changes_data" when running the statement would change data or the schema.

The script, when given, is what is already in their editor: context only. Do not repeat it.
```

- [ ] **Step 4: Run the tests** — expected: 10 pass.
- [ ] **Step 5: Commit** `git commit -m "Ask the provider for a statement, in a fixed shape"`

---

### Task 4: `Command::Ask` on the session

**Files:** Create `crates/tabletist-core/src/backend/ask.rs`; modify `backend.rs`.

Read first: how `Command::Describe` travels (`backend.rs`, every match it is listed in: 2917, 2995, 3074 and the session's handler), `backend/agents.rs:1240-1248` (`describe`, `agent_hidden` on a connection), and `backend/assistant.rs:91-206` (reading the key from the keyring or the command, `spawn_blocking`).

```rust
Command::Ask {
    session: SessionId,
    request: RequestId,
    /// The provider's base URL (`App::assistant_url`).
    base: String,
    from: KeyFrom,
    model: String,
    engine: String,          // "PostgreSQL", "MariaDB", …
    version: Option<String>,
    home: String,
    listed: Vec<ObjectRef>,
    tables: Vec<(ObjectRef, ObjectKind)>,
    sources: Sources,
    script: String,
    text: String,
}

Event::Asked {
    session: SessionId,
    request: RequestId,
    result: Result<Asked, AskFailure>,
}

pub struct Asked { pub answer: Answer, pub sent: Sent, pub took: Duration }
pub enum AskFailure { Key(TestFailed), Schema(String), Ask(AskFailed), Cancelled }
```

`Command`'s `Debug` must not print `script` or `text`; follow how `RunSql` keeps its SQL out.

The handler: `agent_hidden(&sources)` on the session's connection; `describe` each table that `hidden` does not hide (a failed describe is `Schema(message)`); `payload::schema`; the key as `backend/assistant.rs` reads it (`KEY_ACCOUNT`, or the command) — make its `Source`/`usable`/`kept`/`printed` `pub(super)` and reuse them; then `spawn_blocking(ask::ask)`. `Command::Cancel` for the request drops the answer and emits `Cancelled` (the HTTP call is left to finish or time out; say so in a comment). The dialect's name comes from `Driver::dialect()` of the session; a session with none (Redis) answers `Schema("no SQL here")` and the UI never sends one.

- [ ] **Step 1: Write the failing tests** in `backend/ask.rs`, to the pattern of `backend/assistant.rs:228-300` (`Backend::start_with(Waker::default(), Keyring::memory())`, a SQLite session on a temporary file with two tables, a `serve_once` stub):
  - `an_ask_sends_the_schema_of_the_named_table_and_answers` — asserts the request body's `system[1].text` holds `table main.books` and the event's `sent.tables`.
  - `a_hidden_table_never_reaches_the_provider` — `sources` hide `customers`; the body does not contain it; `sent.left_out` names it.
  - `no_key_answers_without_a_request` — empty keyring → `AskFailure::Key(TestFailed::NoKey)`, the stub is never hit.
  - `a_cancelled_ask_answers_cancelled_once` — stub waits 300 ms; `Command::Cancel` → exactly one `Asked` event, `Cancelled`.
- [ ] **Step 2: Run** `$C test -p tabletist-core backend::ask` — expected: does not compile.
- [ ] **Step 3: Implement** as described.
- [ ] **Step 4: Run** the tests, then `$C clippy --locked -p tabletist-core --all-targets -- -D warnings`.
- [ ] **Step 5: Commit** `git commit -m "Answer an Ask on the tab's own connection"`

---

### Task 5: The model, the actions and the app's side

**Files:** Modify `crates/tabletist-core/src/model.rs`, `keymap.rs`; create `src/app/ask.rs`; modify `src/app.rs`, `src/app/commands.rs`.

On `SqlTab`: `pub ask: Option<Ask>` and `pub suggestion: Option<Suggestion>`.

```rust
pub struct Ask {
    pub line: String,
    pub phase: AskPhase,
    /// Take the keyboard on the next frame.
    pub focus: bool,
}
pub enum AskPhase {
    Typing,
    NotSetUp,
    Waiting { request: RequestId, since: Instant },
    /// The assistant wrote no statement and said why.
    Said(String),
    Failed(AskFailure),
}
pub struct Suggestion {
    /// The block's bytes in `SqlTab::text`.
    pub range: Range<usize>,
    /// The script as it was with the block in, to notice typing.
    pub with: String,
    pub says: String,
    pub assumed: Vec<Assumed>,
    pub changes_data: bool,
    pub sent: Sent,
    pub used: Used,
    pub took: Duration,
}
```

Actions: `AskAi { tab, sql_tab }`, `SendAsk { tab, sql_tab }`, `CloseAsk { tab, sql_tab }`, `AcceptAi { tab, sql_tab, run: bool }`, `DiscardAi { tab, sql_tab }`. "Set up AI…" is the existing `Action::ShowSettingsPane(SettingsPane::Assistant)` followed by `CloseAsk`.

Behaviour (`src/app/ask.rs`, `impl App`):

- `AskAi`: nothing when `!settings.ai_enabled` or the driver has no dialect. Otherwise open the field (`Typing`, `focus`), and if the assistant has not looked for the key yet, call the existing `look_for_ai_key`. When the look says there is no key and the key's source is the keyring, the phase is `NotSetUp` (also when the field opens after such a look). A command source is taken as set up.
- `SendAsk`: nothing on an empty line or while `Waiting`. Collect `known` from the tree's loaded nodes, `context::tables(line, text, known)`, the `Sources` as `export_masked`/`src/app.rs:6635` join the person's and the administrator's, the engine's name through `json_part::Engine::of(driver, version)`, the model `settings.ai_model` or `DEFAULT_MODEL`; send `Command::Ask`; phase `Waiting`.
- `Event::Asked` (ignored unless the tab still waits for that request): `Ok` with empty `sql` → `Said(says)`. `Ok` otherwise → close the field, append the block: the text gains `"\n"` (two when the script does not end in a newline, none when it is empty) and the SQL; `range` covers the SQL; `with` is the new text; set `sql.go_to` to the block's first line; the edit is one undo step (Task 7 owns the egui side: set a `pending_block` flag the view turns into an `outside_edit`, as `sql.format` does). `Err(Key(NoKey))` → `NotSetUp`; `Err(Cancelled)` → nothing; any other `Err` → `Failed`.
- `CloseAsk`: while `Waiting`, send `Command::Cancel`; drop the field; `focus_editor = true`.
- `AcceptAi { run }`: drop the suggestion, cursor to the block's end. With `run` and not `changes_data`: `selected = Some(range)` first, then `self.apply(Action::RunSql { tab, sql_tab, all: false })` — `run_sql` runs a selection as typed text, in the tab's own mode, limit and timeout.
- `DiscardAi`: remove `range` and the newlines added before it, one undo step; drop the suggestion.
- Each frame (beside `follow_assistant_pane` at `src/app.rs:1114`): a suggestion whose `with` differs from the tab's text is dropped — typing accepted it.

Keymap: remove `.reserved()` from the four lines at `keymap.rs:1351-1354`; fix `src/ui/keyboard_tests.rs:741` and any test counting built commands. Add `AskAi` to `commands::RUNNABLE` (the count in its type goes up) and to `run_of`.

- [ ] **Step 1: Write the failing tests** in `src/app/ask.rs` (`Harness`, `backend.sent`, `backend.inject`, as `src/app/assistant.rs:336`):
  - `ask_sends_the_named_tables_the_listed_names_and_both_sources`
  - `ask_does_nothing_when_the_assistant_is_off_or_on_redis`
  - `an_answer_lands_under_the_script_and_the_script_is_untouched` (text is `"select 1;\n\nselect 2;"`, range is the last 9 bytes)
  - `an_answer_with_no_sql_is_said_in_the_field_and_the_script_is_untouched`
  - `a_failed_ask_leaves_the_script_untouched`
  - `accept_keeps_the_block_and_accept_and_run_runs_the_block_alone` (the last `Command::RunSql` holds the block's statement only)
  - `accept_and_run_does_not_run_a_block_flagged_as_changing_data`
  - `discard_gives_back_the_script_byte_for_byte` (three scripts: empty, ending in a newline, not)
  - `typing_in_the_script_accepts_the_block`
  - `closing_the_field_while_it_waits_cancels_and_a_late_answer_changes_nothing`
  - `no_key_in_the_keyring_shows_not_set_up`
  Write each in full.
- [ ] **Step 2: Run** `$C test -p tabletist app::ask` — expected: does not compile.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the tests and `$C test -p tabletist keyboard`.
- [ ] **Step 5: Commit** `git commit -m "Keep an Ask and its suggestion on the SQL tab"`

---

### Task 6: The keys

**Files:** Modify `src/ui/keys.rs`.

The chord path does not check `When`. Read `completion_keys` (`keys.rs:1855`) and its call (`:813`): the suggestion's keys are read the same way, in a `suggestion_keys` called only while the active SQL tab has a suggestion and before the editor's own Tab, ⌘↩ and Esc are read, consuming the key. Order when several hold: an open Ask field owns Enter and Esc (Task 7 reads them at the field); a completion list comes before a suggestion; a suggestion comes before `RunStatement` and `LeaveEditor`.

`AskAi`: in the SQL editor block (`:826`), `on(input, Command::AskAi, Scope::SqlEditor).fresh` → `Action::AskAi`. On Omarchy `ctrl+k` from Results stays `PaneUp`: `AskAi` is `Mode::Auto` and holds only while the script has the keyboard; add a test rather than code.

- [ ] **Step 1: Write the failing tests** in `src/ui/ask_tests.rs` (helpers `editor(look, driver, text)` copied from `src/ui/editor_results_tests.rs:24`, a `suggest(&mut harness, sql)` that opens the field, sends, and injects an `Event::Asked`), each for `Look::macos()` and the Omarchy look:
  - `cmd_k_opens_the_ask_field_and_ctrl_k_in_omarchy`
  - `ctrl_k_from_results_still_gives_the_keyboard_back_to_the_script` (Omarchy)
  - `tab_accepts_and_inserts_no_tab`
  - `cmd_enter_accepts_and_runs_the_block_not_the_statement_under_the_caret`
  - `esc_discards_and_does_not_leave_the_editor`
  - `with_a_completion_list_open_tab_inserts_the_completion_and_the_block_stays`
  - `window_rewritten_chords`: send the keys as the window sends them (memory: a plain key event proves nothing for some chords; ⌘K, Tab, ⌘↩ and Esc are not among the rewritten ones — assert with `harness.press`).
- [ ] **Step 2: Run** `$C test -p tabletist ask_tests` — expected: fail (no field, keys fall through).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the tests.
- [ ] **Step 5: Commit** `git commit -m "Read the assistant's four keys in the SQL editor"`

---

### Task 7: The field, the block and the card — the classic look

**Files:** Create `src/ui/ask.rs`; modify `src/ui/sql_editor.rs`, `src/ui/sql_text.rs`, `src/ui/mod.rs`.

Read the `MacAiAsk` and `MacAiAskDark` boards and state 1 of `MacAiStates` first.

- **Toolbar** (`mac_toolbar`, `sql_editor.rs:827`): an **Ask** button with its key, after Explain and before Format, as drawn. Not drawn when `!settings.ai_enabled` or the driver has no dialect.
- **The field**: a band between the toolbar and the script while `sql.ask` is set. A single-line `TextEdit` (model: `quick_open.rs:495`), hint "Describe the query you want…", `focus::hint` as the command line does. Enter → `SendAsk`; Esc → `CloseAsk`. At its right "↩ ask · esc close". While `Waiting`: the line is read as text, with a spinner and "esc cancel".
- **The Context line** under it: "Context", one chip per table `context::tables` picks for the line as typed (recomputed each frame from the tree; no request is made), "+ N table names", then "schema only · hidden tables and masked values are never sent". No "+ table" and no "What is sent?" yet.
- **Not set up** (state 1): the card under the field with its title, its paragraph, **Set up AI…** and **Not now** (`CloseAsk`), and the board's last line.
- **Failed / Said**: under the field, one sentence per case and the provider's own message under it, muted:

  | Case | Sentence |
  |---|---|
  | `Key(Keyring(_))`, `Key(Command(_))` | The API key could not be read. |
  | `Ask(Provider(Refused))` | The provider refused the API key. |
  | `Ask(Provider(Unreachable))` | The provider could not be reached. |
  | `Ask(Provider(TimedOut(_)))` | The provider did not answer in time. |
  | `Ask(Provider(Status { status: 429, .. }))` | The provider's rate limit was reached. Try again in a moment. |
  | `Ask(Provider(Status { .. }))`, `Unreadable` | The provider answered with an error. |
  | `Ask(Declined)` | The assistant declined this request. |
  | `Ask(CutOff)` | The answer was cut off before it was finished. |
  | `Ask(Shape)` | The answer could not be read. |
  | `Schema(_)` | The tables' schema could not be read. |
  | `Said(text)` | the text itself |

- **The block** (`sql_text.rs`): the rows of `suggestion.range` get the green wash behind the text and a green line number, as drawn; nothing else about the field changes. When `pending_block` is set, put the app's edit into the field's undo history with `outside_edit` (model: `insert_completion`, `sql_text.rs:291`), and the same for Discard's removal.
- **The card** beside the block: the sentence, "Assumed" with one row per assumption (a guess reads "<phrase> → <reading> · a guess: values are not sent", in the warning ink), then **Accept ⇥**, **Accept and run ⌘↩** (disabled when `changes_data`, tooltip "This statement changes data. Accept it, then run it yourself."), **Discard esc**. No Refine, no "▾". Place it as the board does; when the editor is too narrow for it beside the block, under the block.
- **Footer** (`sql_editor.rs:78`, classic only): while a suggestion shows, "Claude · your API key" and "N tables, schema only · X tokens in · Y out · Z s" as drawn (tokens as `0.9k` from 1,000 up).

- [ ] **Step 1: Write the failing tests** in `src/ui/ask_tests.rs` (accessibility tree, as `assistant_settings_tests.rs` does; no pixel checks):
  - `the_toolbar_has_ask_and_not_with_the_assistant_off_nor_on_redis`
  - `the_field_takes_the_keyboard_enter_sends_and_esc_closes`
  - `the_context_line_names_the_tables_the_typed_line_names`
  - `not_set_up_offers_settings_and_set_up_ai_opens_the_assistants_pane`
  - `each_failure_has_its_sentence_and_the_providers_words` (one case per table row)
  - `the_card_says_what_the_block_does_and_marks_a_guess`
  - `accept_and_run_is_disabled_for_a_block_that_changes_data`
  - `the_buttons_do_what_the_keys_do` (click Accept, Accept and run, Discard)
  - `undo_after_an_answer_takes_the_block_out_and_redo_puts_it_back`
  - `the_footer_says_what_was_sent_and_what_it_took`
- [ ] **Step 2: Run** — expected: fail.
- [ ] **Step 3: Implement.** Render a throwaway scene on the Bookshop demo data and look at it against the board (memory: shots render headless; nothing of it is committed).
- [ ] **Step 4: Run** the tests; `assets/i18n/update.sh`; translate the new strings in `ru.po` and `pt-BR.po`.
- [ ] **Step 5: Commit** `git commit -m "Draw Ask and its suggestion in the SQL editor"`

---

### Task 8: The Omarchy look

**Files:** Modify `src/ui/ask.rs`, `src/ui/sql_editor.rs`, `src/ui/sql_text.rs`.

Read panel 1 of `OmarchyAi` and panel 1 of `OmarchyAiStates` first.

- `terminal_toolbar` gets no button; `ctrl+k` is the way in.
- The `ask>` line is the last row of the editor pane (model for a one-line terminal field: `command_line`, `workspace.rs:2735`). Opening it puts the editor in insert on that line; Enter sends, Esc closes and gives the keyboard back to the script. While waiting: `ask> <line>` muted and "asking… esc cancel".
- The block's rows: the green wash and `+ N` in the gutter, as drawn.
- The card under the block, with the accent line at its left: the sentence; `assumed: <phrase> → <reading>` per assumption; `guess: <reading> · values are not sent, check it` in the warning ink; `sent: schema of N tables · 0.9k tokens`. No `[c] change`, no `? what is sent`.
- The hint row above the `ask>` line while a block shows: `tab accept`, `ctrl+enter accept + run` (left out when `changes_data`), `esc drop`. No `ctrl+k refine`.
- Not set up: the card of `OmarchyAiStates` panel 1: `no ai provider yet`, its paragraph, `enter open settings   esc not now`.
- Failures: the same sentences, lower-case, on the row above the `ask>` line.

- [ ] **Step 1: Write the failing tests**: the Task 7 list again for the Omarchy look where a row applies (no toolbar test; `enter_on_not_set_up_opens_settings`; `the_hint_row_leaves_out_accept_and_run_for_a_block_that_changes_data`; `esc_from_the_ask_line_gives_the_keyboard_back_to_the_script`).
- [ ] **Step 2: Run** — expected: fail.
- [ ] **Step 3: Implement**, and look at a throwaway scene against the board.
- [ ] **Step 4: Run** the tests; `assets/i18n/update.sh`; the two catalogs.
- [ ] **Step 5: Commit** `git commit -m "Ask in the Omarchy look"`

---

### Task 9: The pages, the canvas and the checks

**Files:** Modify `docs/src/content/docs/sql-editor.md`, `keyboard-shortcuts.md` (lines 66 and 716 say Ask AI is not built), `omarchy-keys.md`, `settings-window.md` (the switch now hides Ask).

- [ ] **Step 1:** `sql-editor.md` gets a section "Ask": what it does, what is sent (the schema of the named tables and the schema's table names; never rows, values, hidden tables or masked values), the four keys in both looks with `:look[...]` markers, that nothing runs by itself, that "Accept and run" runs in the tab's own mode, limit and timeout, and that Redis has none. Name `linux` with `mac` and `win` for the classic looks.
- [ ] **Step 2:** The two keys pages: the four commands, and the "not built yet" sentences lose Ask AI.
- [ ] **Step 3:** `cd docs && npm run check`.
- [ ] **Step 4:** The canvas: bring `MacAiAsk`, `MacAiAskDark`, `OmarchyAi` and `OmarchyAiStates` in line with what was built once Igor has answered the departures (fetch the artifact again first; a newer version than the one read for this plan exists). Nothing of the canvas is committed.
- [ ] **Step 5:** The four checks, the catalog check, and a scratch-crate type check of the changed code for Windows and macOS.
- [ ] **Step 6: Commit** `git commit -m "Describe Ask on the website"`, then open the PR: what is built, the six departures, what waits for 1c, what was not verified (a real provider call, the panes seen running).

---

## Self-review notes

- Spec coverage for this PR: the field, the Context line, the block, the sentence and assumptions, a guess marked, Accept, Accept and run in the same transaction, limit and timeout, Discard, the footer, the six engines each told its dialect, no Ask on Redis, the not-set-up state, each error's sentence with the raw message, the script untouched by a failure, cancel with Esc. Left for 1c and named above: "What is sent?", "+ table", Refine, the Log rows.
- The spec's five open choices (Notes, 1) are still open; this PR leans on two of them: schema only by default, and "Accept and run" for reads.
- The key-state gap from PR 1: the key is looked for when the field first opens, not only when Settings shows the pane.
