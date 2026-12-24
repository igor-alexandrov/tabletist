# AI assistant 1c: What is sent?, + table, Refine and the Log — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use rubypowers:subagent-driven-development (recommended) or rubypowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Before a request goes, the person can see exactly what it will send and copy the request body; they can add a table to it; they can refine a suggested block; and every request is a row in the Agents tab's Log under the agent "Assistant".

**Architecture:** A new session command, `Command::Preview`, runs the same `prepared` step as `Command::Ask` (describe, hidden and masked rules) but sends nothing: it answers with the `Sent` list and the request body as text. The person's added tables live on `Ask` and go first into `AskJob.tables`. Refine opens the field over a shown block with the last request in it; the answer replaces the block. The backend writes one `tabletist_mcp::log::Entry` per request into `agents.sqlite3` (the same file and columns the MCP server uses), opened on demand, and the app refreshes open Log views when the answer lands.

**Tech Stack:** Rust 1.98, egui, `serde_json`, `tabletist_mcp::log::{Log, Entry}`, the session backend.

**Spec:** `docs/superpowers/specs/2026-12-11-ai-assistant-design.md`, run 1, third PR (decisions 7 and 8 apply). #445 and #447 are merged.

**Boards:** `MacAiAskMore` and `OmarchyAiMore` (drawn for this PR), state 6 of `MacAiStates`, panel 4 of `OmarchyAiStates`, `MacAgentsTabLog`, `OmarchyMcpActivity` (https://claude.ai/artifact/4FtP3GnsXevWfpBsotjVb6). Read the board before drawing anything; take control states from the Components artboards.

---

## Before you start

- `cargo` is `~/.cargo/bin/cargo`. `$C` below means `CARGO_TARGET_DIR=$PWD/target ~/.cargo/bin/cargo`. Never build in `/tmp`.
- zsh: write `${VAR}:x`, never name a variable `path`, chain commit steps with `&&`.
- Commits are signed through 1Password. "agent refused operation" means it is locked: stage, say so, wait. No attribution lines.
- The four checks (AGENTS.md): `$C fmt --all --check`, `$C clippy --locked --workspace --all-targets -- -D warnings`, `$C test --locked --workspace --all-targets --no-fail-fast` (the Redis probe test fails here on Valkey; known), `RUSTDOCFLAGS='-D warnings' $C doc --locked --workspace --no-deps`. Then `assets/i18n/update.sh` and `cd docs && npm run check`.
- No test calls the real provider. No design or pixel checks. Screenshots stay local, Bookshop demo data only.
- The API key is never logged, `Debug`-printed, copied or written to a file. "Copy full payload" copies the body only; the key travels in a header that is never part of it.
- The request text, the script and the SQL are not `Debug`-printed (hand-written `Debug` on every new type that holds them).
- Nothing decides by a statement's name.
- Views do not mutate app state except a control's own value, a reported cursor, or a one-time flag taken with `std::mem::take`; a view never gains an `App` argument; a view never paints a control's focus ring (`focus::hint`).
- Terminal-look strings are lower-case in source.

## What this PR builds, and what waits

Built: "What is sent?" in both looks (classic popover from the Context line or ⌘G in the field; Omarchy card from `ctrl+g` on the `ask>` line), exact because the session prepares it; "Copy full payload"; "+ table" (classic menu from the Context line; Omarchy picker from `+` in the card) and the chips' ×; Refine (classic Refine… on the card and ⌘K over a block; Omarchy `ctrl+k` over a block); the Log's Assistant rows and their pane in both looks; the pages.

Waits for run 2: "Needs a choice", Preview rows, the retry. Run 5: production asks first, the policy keys. Run 6: column stats and sample rows, "Change for this connection".

## Departures and choices, each needs Igor's yes in the PR

Answered before this plan (2026-12-13): the Log row keeps the request and the answer's SQL, not the script or the schema text; "What is sent?" is prepared on the session; Omarchy reaches it with `ctrl+g` and adds a table with `+` in it; Omarchy `ctrl+k` over a block refines (this replaces decision 8's "does nothing").

Still to put up:

1. **The assistant's facts go in the Log's `params` column as JSON** (`{"tables": [...], "names": 14, "model": "...", "tokens": {"in": 912, "out": 204}}`), with `agent = "Assistant"`, `tool = "ask"`, `transport = "app"`. The log's columns were fixed so the file never changes; a new column would set every existing log aside as `.bad`.
2. **Every request is a row, whatever it ended in**: `ok`, `error` (the provider's or the schema's failure), `refused` (the hidden rules need a look), `cancelled`. A request refused in the app before the session (an unread policy) is not a row: nothing reached the session.
3. **The token count in "What is sent?" is an estimate**, the body's length over four, shown with "≈". The footer after an answer keeps the provider's own count.
4. **⌘G** opens "What is sent?" from the classic field too (the board's link is the main way). One command, `what_is_sent`, bound `cmd+g` / `ctrl+g`, readable only while the field has the keyboard (`When::Asking`, new).
5. **The card's and picker's keys in Omarchy (`+`, `y`, `x`, `esc`, `ctrl+n`/`ctrl+p`, `enter`) are read by the card, not the keymap**, as the Ask field's Enter and Esc are: the keys file cannot rebind them.
6. **An added table stays for the tab's next requests until the field closes**, and goes before the tables the words name, so the limit of 20 never drops it.
7. **Classic ⌘K over a block refines** (the field opens with the last request), where in 1b it opened an empty field and a second answer went under the first.
8. **"Copied the request"** is the toast (classic) and status line (Omarchy) after Copy full payload.
9. **The Log list shows an Assistant row's request words, not its SQL**, in the Request column; the pane shows both, with "The editor's script and the schema text are not logged."

## File structure

| File | What it holds |
|---|---|
| `crates/tabletist-core/src/assistant/ask.rs` (modify) | `pub fn payload(&Asked) -> String` (the body, pretty JSON) |
| `crates/tabletist-core/src/assistant/payload.rs` (modify) | `Sent.columns: Vec<usize>` beside `tables` |
| `crates/tabletist-core/src/backend/ask.rs` (modify) | `preview()`, `Previewed`, the Log entry and its writing, `AskJob.{connection, log}` |
| `crates/tabletist-core/src/backend.rs` (modify) | `Command::Preview`, `Event::Previewed`, their arms |
| `crates/tabletist-core/src/model.rs` (modify) | `Ask.{added, refines, sent}`, `WhatIsSent`, five `Action`s |
| `crates/tabletist-core/src/keymap.rs` (modify) | `Command::WhatIsSent`, `When::Asking` |
| `src/app/ask.rs` (modify) | the new actions, `previewed`, refine in `open_ask`/`put_block`, the Log refresh |
| `src/ui/ask.rs` (modify) | the Context line's "+ table", chips' ×, "What is sent?" popover; Omarchy card and picker; Refine… button; `refine>` |
| `src/ui/keys.rs` (modify) | `WhatIsSent` from the field |
| `src/ui/agents.rs` (modify) | the Assistant row's Request column and pane |
| `src/ui/ask_tests.rs`, `src/ui/agents_tests.rs` (modify) | both looks' tests |
| `docs/src/content/docs/sql-editor.md`, `keyboard-shortcuts.md`, `omarchy-keys.md`, `agents.md` (modify) | the pages |

---

### Task 1: The request body as text, and each table's column count

**Files:**
- Modify: `crates/tabletist-core/src/assistant/ask.rs` (the private `body` at about :200)
- Modify: `crates/tabletist-core/src/assistant/payload.rs` (`Sent`, `schema`)

- [ ] **Step 1: Write the failing tests**

In `assistant/ask.rs`'s `mod tests`:

```rust
#[test]
fn the_payload_is_the_body_that_is_sent_and_holds_no_key() {
    let asked = asked();
    let payload = payload(&asked);
    let parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(parsed, body(&asked));
    assert!(payload.contains('\n'), "pretty, to be read");
    assert!(!payload.contains("x-api-key"));
}
```

In `assistant/payload.rs`'s `mod tests` (use the module's existing table helpers; `two_tables()` below stands for the helper that builds two described tables, one with 6 columns and one with 4 — name it as the module does):

```rust
#[test]
fn each_table_sent_says_how_many_columns_went() {
    let sent = schema(&server(), &[], &two_tables(), &Hidden::default());
    assert_eq!(sent.tables.len(), sent.columns.len());
    assert_eq!(sent.columns, vec![6, 4]);
}
```

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked -p tabletist-core assistant::`
Expected: FAIL, `payload` and `columns` are not found.

- [ ] **Step 3: Implement**

`assistant/ask.rs`, beside `body`:

```rust
/// The request's body as it goes to the provider, laid out to be read:
/// what "Copy full payload" copies. The key is a header, never part of
/// it.
pub fn payload(asked: &Asked) -> String {
    serde_json::to_string_pretty(&body(asked)).unwrap_or_default()
}
```

`assistant/payload.rs`: add to `Sent`, after `tables`:

```rust
    /// How many columns of each of `tables` went, in their order.
    pub columns: Vec<usize>,
```

and in `schema`, where a table's columns are written and the table pushed onto `tables`, push `table.structure.columns.len()` onto `columns` in the same place. Add `.field("columns", &self.columns.len())` to `Sent`'s `Debug`.

- [ ] **Step 4: Run them, see them pass**

Run: `$C test --locked -p tabletist-core assistant::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/assistant && git commit -m "Give the assistant's request body as text, and each table's column count"
```

### Task 2: `Command::Preview` on the session

**Files:**
- Modify: `crates/tabletist-core/src/backend/ask.rs`
- Modify: `crates/tabletist-core/src/backend.rs` (`Command::Ask` at about :252, its arm at about :3653, `Event::Asked` at about :624)

- [ ] **Step 1: Write the failing tests** (in `backend/ask.rs`'s `mod tests`, with its `connected()`, `job(base, tables)` helpers and its event reader)

```rust
#[tokio::test]
async fn a_preview_describes_and_sends_nothing() {
    let (backend, session) = connected().await;
    let base = unreached(); // a base URL no request may reach
    let mut job = job(&base, &["book_covers", "publishers"]);
    job.text = "covers per publisher".into();
    backend.send(Command::Preview { session, request: RequestId(1), ask: Box::new(job) });
    let Event::Previewed { result: Ok(previewed), .. } = next_event(&backend).await else {
        panic!("no preview");
    };
    assert_eq!(previewed.sent.tables.len(), 2);
    assert!(previewed.payload.contains("covers per publisher"));
    assert!(previewed.payload.contains("book_covers"));
    assert_unreached(&base);
}

#[tokio::test]
async fn a_preview_leaves_a_hidden_table_out_as_an_ask_does() {
    let (backend, session) = connected().await;
    let mut job = job(&unreached(), &["book_covers", "customers"]);
    job.sources = hides("customers");
    backend.send(Command::Preview { session, request: RequestId(1), ask: Box::new(job) });
    let Event::Previewed { result: Ok(previewed), .. } = next_event(&backend).await else {
        panic!("no preview");
    };
    assert_eq!(previewed.sent.left_out.len(), 1);
    assert!(!previewed.payload.contains("customers ("));
}
```

(`next_event` and `hides` stand for the module's existing event reader and hidden-sources helper; use theirs.)

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked -p tabletist-core backend::ask::`
Expected: FAIL to compile, `Command::Preview` and `Event::Previewed` do not exist.

- [ ] **Step 3: Implement**

`backend/ask.rs`:

```rust
/// What a request would send, worked out on the session and sent
/// nowhere. `Debug` prints lengths only.
#[derive(Clone, PartialEq, Eq)]
pub struct Previewed {
    pub sent: Sent,
    /// The body as the provider would get it ([`ask::payload`]).
    pub payload: String,
}

impl std::fmt::Debug for Previewed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Previewed")
            .field("sent", &self.sent)
            .field("payload", &self.payload.len())
            .finish()
    }
}

/// The session's part of "What is sent?": what [`run`] does before the
/// provider, and nothing after. What comes back is the error that lost
/// the session, if one did.
pub(super) async fn preview(
    connection: &Connection,
    outbox: &Outbox,
    (session, request): (SessionId, RequestId),
    job: &AskJob,
) -> Option<Error> {
    let (result, lost) = match prepared(connection, job).await {
        Ok((asked, sent)) => (Ok(Previewed { payload: ask::payload(&asked), sent }), None),
        Err(error) => {
            let lost = error.is_connection_lost().then(|| error.clone());
            (Err(AskFailure::of(&error)), lost)
        }
    };
    outbox.emit(Event::Previewed { session, request, result });
    lost
}
```

`backend.rs`: `Command::Preview { session: SessionId, request: RequestId, ask: Box<AskJob> }` beside `Command::Ask`, dispatched beside it to `ask::preview(&connection, &outbox, (session, request), ask)`; `Event::Previewed { session: SessionId, request: RequestId, result: Result<ask::Previewed, ask::AskFailure> }` beside `Event::Asked`. A Cancel needs nothing: a preview never leaves the session. Re-export `Previewed` where `AskAnswered` is.

- [ ] **Step 4: Run them, see them pass**

Run: `$C test --locked -p tabletist-core backend::ask::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/backend.rs crates/tabletist-core/src/backend/ask.rs && git commit -m "Prepare an Ask on its session without sending it"
```

### Task 3: Every request is a row in the agents' log

**Files:**
- Modify: `crates/tabletist-core/src/backend/ask.rs` (`AskJob`, `Asks`, `run`)
- Modify: `src/app/ask.rs` (`send_ask` fills the new fields)

- [ ] **Step 1: Write the failing tests** (in `backend/ask.rs`'s `mod tests`; open the log in a tempdir as `backend/agents.rs`'s log tests do)

```rust
#[tokio::test]
async fn an_answered_ask_is_a_row_of_the_log_without_the_script() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("agents.sqlite3");
    let (backend, session) = connected().await;
    let base = provider_answering("SELECT 1"); // the module's stub provider
    let mut job = job(&base, &["book_covers"]);
    job.text = "one".into();
    job.script = "-- private notes".into();
    job.log = Some(file.clone());
    job.connection = ("c1".into(), "Bookshop".into());
    ask(&backend, session, 1, job);
    assert!(matches!(answer(&backend).await, Event::Asked { result: Ok(_), .. }));
    let page = read_log(&file).await; // Log::open_to_read + page(default filter)
    let entry = &page.calls[0].entry;
    assert_eq!(entry.agent, "Assistant");
    assert_eq!(entry.tool, "ask");
    assert_eq!(entry.transport, "app");
    assert_eq!(entry.request.as_deref(), Some("one"));
    assert_eq!(entry.sql.as_deref(), Some("SELECT 1"));
    assert_eq!(entry.result, "ok");
    assert_eq!(entry.connection_id.as_deref(), Some("c1"));
    let params: serde_json::Value = serde_json::from_str(entry.params.as_deref().unwrap()).unwrap();
    assert_eq!(params["tables"], serde_json::json!(["book_covers"]));
    assert!(!format!("{entry:?}").contains("private notes"));
}

#[tokio::test]
async fn a_cancelled_ask_is_a_cancelled_row() {
    // as above, with the provider stub held and a Cancel sent before it answers:
    // the row's result is "cancelled", its sql None.
}
```

Write the second test out in full in the same shape: hold the stub (`serve_once` with a wait), send `Command::Cancel { session, request }`, wait for `Event::Asked { result: Err(AskFailure::Cancelled) }`, read the log, assert `result == "cancelled"` and `sql == None`.

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked -p tabletist-core backend::ask::`
Expected: FAIL to compile, `AskJob` has no `log` or `connection`.

- [ ] **Step 3: Implement**

`AskJob` gains (and its `Debug` prints `log.is_some()` and the connection's id only):

```rust
    /// The agents' log every request is written to, where there is one.
    pub log: Option<std::path::PathBuf>,
    /// The connection's id and its name, as a log row names it.
    pub connection: (String, String),
```

`Asks` gains `log: Arc<Mutex<Option<(PathBuf, Log)>>>`, and:

```rust
    /// The log at `file`, opened the first time it is asked for and kept.
    /// A log that cannot be opened is said in the app's own log and
    /// skipped: a request is never held back by it.
    fn log(&self, file: &Path) -> Option<Log> {
        let mut kept = lock(&self.log);
        if let Some((_, log)) = kept.as_ref().filter(|(at, _)| at == file) {
            return Some(log.clone());
        }
        match Log::open(file) {
            Ok(opened) => {
                *kept = Some((file.to_path_buf(), opened.log.clone()));
                Some(opened.log)
            }
            Err(error) => {
                log::warn!("the agents' log could not be opened: {error}");
                None
            }
        }
    }
```

A pure function builds the row:

```rust
/// The log's row for a request: the person's words and the statement
/// that came back, never the script or the schema's text. The facts the
/// log has no column for go in `params`, as JSON.
fn entry(job: &AskJob, session: SessionId, at_ms: i64, result: &Result<AskAnswered, AskFailure>, took: Duration) -> Entry {
    let (answered, outcome, message) = match result {
        Ok(answered) => (Some(answered), "ok", None),
        Err(AskFailure::Cancelled) => (None, "cancelled", None),
        Err(AskFailure::Refused(_)) => (None, "refused", Some("the hidden rules need a look".to_owned())),
        Err(failure) => (None, "error", Some(said(failure))),
    };
    let params = answered.map(|answered| {
        serde_json::json!({
            "tables": answered.sent.tables.iter().map(ObjectRef::to_string).collect::<Vec<_>>(),
            "names": answered.sent.names,
            "model": job.model,
            "tokens": { "in": answered.answer.used.tokens_in, "out": answered.answer.used.tokens_out },
        })
        .to_string()
    });
    Entry {
        at_ms,
        session: session.0.to_string(),
        agent: "Assistant".into(),
        project: None,
        transport: "app".into(),
        connection_id: Some(job.connection.0.clone()),
        connection: Some(job.connection.1.clone()),
        tool: "ask".into(),
        sql: answered.map(|answered| answered.answer.sql.clone()).filter(|sql| !sql.is_empty()),
        params,
        request: Some(job.text.clone()),
        result: outcome.into(),
        code: None,
        message,
        ran_as: None,
        rows: None,
        matched: None,
        columns: answered.map(|answered| answered.sent.tables.len() as i64),
        bytes: None,
        masked: answered
            .filter(|answered| !answered.sent.masked.is_empty())
            .map(|answered| serde_json::json!(answered.sent.masked).to_string()),
        took_ms: Some(took.as_millis() as i64),
    }
}
```

`prepared` returns `Error::Agent(_)` when the hidden rules need a look: carry that as a new `AskFailure::Refused(String)` (beside `Schema`), mapped from `Error::Agent` in `AskFailure::of`, and shown by the app with the same sentence as `Schema` today. `said` gives `Refused` the same "(details left out)" as `Schema`. Check `ObjectRef`'s display for `tables` (schema-qualified outside the home schema, as `Sent.masked` is); use the same helper `payload.rs` uses for `masked`.

In `run`, the `answer` closure becomes async-aware: it records first, then emits, so a Log view re-read on `Event::Asked` finds the row. Take `at_ms` and a start `Instant` at the top of `run`. Where the answer is told from inside the spawned task, `record` there before `outbox.emit`; where it is told in `run` (a schema failure, a cancel before the call), `await` the record before returning. A failed record is `log::warn!`ed (its error names the file, never the call) and the answer is told anyway.

`src/app/ask.rs` `send_ask`: fill `log: Some(self.dirs.agents_log_file())` and `connection: (workspace.saved.id.to_string(), workspace.saved.name.clone())` (use the names the workspace's saved connection has; `log_called` uses the same id).

- [ ] **Step 4: Run them, see them pass**

Run: `$C test --locked -p tabletist-core backend::ask::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/backend/ask.rs src/app/ask.rs && git commit -m "Write every Ask to the agents' log under Assistant"
```

### Task 4: The model, the actions and the app's side

**Files:**
- Modify: `crates/tabletist-core/src/model.rs` (`Ask` at about :6830, the Ask actions at about :1094)
- Modify: `src/app.rs` (route the new actions to `ask_action`; `Event::Previewed` to `self.previewed`; after `self.asked(...)`, `self.log_called(Some(conn))`)
- Modify: `src/app/ask.rs`

- [ ] **Step 1: Write the failing tests** (in `src/app/ask.rs`'s `mod tests`, with `editor_on`, `ask`, `answered`, `answer`)

```rust
#[test]
fn an_added_table_goes_first_and_stays_until_the_field_closes() {
    let (mut harness, tab, id) = editor_on(/* Bookshop with book_covers, publishers */);
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    harness.app.apply(Action::AddAskTable { tab, sql_tab: id, table: object("publishers") });
    let (_, _) = ask(&mut harness, tab, id, "covers per kind");
    let Command::Ask { ask: job, .. } = last_sent(&harness.app) else { panic!() };
    assert_eq!(job.tables[0].0.name, "publishers");
    assert!(sql(&harness, tab, id).ask.as_ref().unwrap().added.len() == 1);
    harness.app.apply(Action::CloseAsk { tab, sql_tab: id });
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    assert!(sql(&harness, tab, id).ask.as_ref().unwrap().added.is_empty());
}

#[test]
fn what_is_sent_prepares_on_the_session_and_shows_what_came() {
    let (mut harness, tab, id) = editor_on(/* … */);
    harness.app.apply(Action::AskAi { tab, sql_tab: id });
    type_line(&mut harness, tab, id, "covers per publisher");
    harness.app.apply(Action::ShowWhatIsSent { tab, sql_tab: id });
    let Command::Preview { request, .. } = last_sent(&harness.app) else { panic!() };
    assert!(matches!(sent_of(&harness, tab, id), Some(WhatIsSent::Reading { .. })));
    harness.app.previewed(request, Ok(previewed("SELECT-free body")));
    assert!(matches!(sent_of(&harness, tab, id), Some(WhatIsSent::Shown(_))));
}

#[test]
fn copy_full_payload_copies_the_body_and_says_so() {
    // after the test above: Action::CopyAskPayload puts the payload in
    // harness.app.to_clipboard and "Copied the request" in harness.app.said
}

#[test]
fn refine_opens_the_field_with_the_last_request_and_the_answer_replaces_the_block() {
    let (mut harness, tab, id) = editor_on(/* … */);
    let ids = ask(&mut harness, tab, id, "covers per publisher");
    answered(&mut harness, ids, Ok(answer("SELECT 1;", false)));
    let before = sql(&harness, tab, id).text.clone();
    harness.app.apply(Action::RefineAi { tab, sql_tab: id });
    assert_eq!(sql(&harness, tab, id).ask.as_ref().unwrap().line, "covers per publisher");
    let ids = ask(&mut harness, tab, id, "covers per publisher, only ebooks");
    let Command::Ask { ask: job, .. } = last_sent(&harness.app) else { panic!() };
    assert!(job.script.contains("SELECT 1;"), "the block goes as context");
    answered(&mut harness, ids, Ok(answer("SELECT 2;", false)));
    let text = &sql(&harness, tab, id).text;
    assert!(!text.contains("SELECT 1;"));
    assert!(text.contains("SELECT 2;"));
    assert_eq!(text.len(), before.len() - "SELECT 1;".len() + "SELECT 2;".len());
}

#[test]
fn a_refine_whose_block_was_typed_over_puts_its_answer_under_the_script() {
    // RefineAi, then the script changes (the suggestion is no longer
    // suggested), then the answer: the old block stays as text, the new
    // one goes under it.
}

#[test]
fn the_terminal_looks_ctrl_k_over_a_block_refines() {
    // Look::omarchy(): AskAi while a block shows opens the field with the
    // last request (where 1b returned without a change).
}
```

Write each test body out in full following the first one's shape; `object(name)`, `type_line`, `sent_of` and `previewed(payload)` are small helpers to add at the top of the module.

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked --lib app::ask::`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`model.rs` — `Ask` gains:

```rust
    /// Tables the person added to the request: they go first, before the
    /// ones its words name, and stay for this field's next requests.
    pub added: Vec<(ObjectRef, ObjectKind)>,
    /// The suggestion this request refines: its answer takes the block's
    /// place, while the block is still the script's as it was suggested.
    pub refines: bool,
    /// "What is sent?", while it shows.
    pub sent: Option<WhatIsSent>,
```

```rust
/// "What is sent?" for the field's line as it was when it was asked for.
#[derive(Clone, PartialEq, Eq)]
pub enum WhatIsSent {
    /// The session is preparing it.
    Reading { request: RequestId },
    Shown(Previewed),
    /// The session could not prepare it: its sentence.
    Failed(AskFailure),
}
```

(hand-written `Debug`, variant names only). Actions, each `{ tab: ConnTabId, sql_tab: TabId }` plus their own field: `AddAskTable { table: (ObjectRef, ObjectKind) }`, `RemoveAskTable { table: ObjectRef }`, `ShowWhatIsSent`, `CloseWhatIsSent`, `CopyAskPayload`, `RefineAi`.

`src/app/ask.rs`:
- `Listed::named` callers: `send_ask` builds `tables` as `ask.added` then `listed.named(...)` without the ones already added; `Context::of` takes `added` and shows them as chips first; `ContextOf` gains `added: Vec<ObjectRef>` so the cache is redone.
- `show_what_is_sent`: builds the same `AskJob` as `send_ask` (factor the building into `fn job(&self, tab, id) -> Result<AskJob, AskPhase>` used by both), sends `Command::Preview`, sets `ask.sent = Some(WhatIsSent::Reading { request })`. An empty line previews too (the script and schema still go). A line edit after it was shown closes it (`ask.sent = None` in the field's line change, which the app sees through the existing `Action` that sets the line — check how `line` reaches `Ask` today and clear `sent` there).
- `previewed(request, result)`: finds the `Ask` whose `sent` is `Reading { request }` and sets `Shown` or `Failed`; any other is dropped.
- `copy_ask_payload`: `self.to_clipboard = Some(payload.clone())`, `self.said = Some(gettext(locale, "Copied the request").into_owned())`.
- `RefineAi` and `AskAi` over a suggested block (both looks): `sql.ask = Some(Ask { line: suggestion.asked.clone(), phase: Typing, focus: true, added: vec![], refines: true, sent: None })`. Remove 1b's terminal early return in `open_ask`.
- `put_block`: when `ask.refines` and `sql.suggested()` is still the block, take the old `added` range out of the text first (as `discard_ai` does), then put the new block where it was. Otherwise as today.
- `close_ask`: clears `added` with the field (a new field starts empty).
- After `self.asked(...)` in `src/app.rs`, find the workspace's connection id and call `self.log_called(Some(id))` so an open Log view re-reads.

- [ ] **Step 4: Run them, see them pass**

Run: `$C test --locked --lib app::ask::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/model.rs src/app.rs src/app/ask.rs && git commit -m "Add tables to an Ask, show what it sends, and refine a block"
```

### Task 5: The keys

**Files:**
- Modify: `crates/tabletist-core/src/keymap.rs`
- Modify: `src/ui/keys.rs`

- [ ] **Step 1: Write the failing test** (in `src/ui/ask_tests.rs`, for both looks)

```rust
#[test]
fn the_what_is_sent_key_works_from_the_field_only() {
    for look in looks() {
        let mut harness = editor(look, Driver::Sqlite, "SELECT 1;");
        press(&mut harness, what_is_sent_key(&look)); // cmd+g or ctrl+g
        assert!(!previews(&harness), "not from the script");
        harness.app.apply(ask_action(&harness));
        type_ask(&mut harness, "covers");
        press(&mut harness, what_is_sent_key(&look));
        assert!(previews(&harness), "{look:?}");
    }
}
```

- [ ] **Step 2: Run it, see it fail**

Run: `$C test --locked --lib ask_tests::the_what_is_sent_key`
Expected: FAIL.

- [ ] **Step 3: Implement**

`keymap.rs`: `When::Asking` ("The Ask field has the keyboard."); `Command::WhatIsSent = "what_is_sent"`, info `msgid("What is sent?")`, row `ANSWER`, group `Ai`; binding:

```rust
        bind(
            C::WhatIsSent,
            SQL_EDITOR,
            keys(&[k("cmd+g")]),
            keys(&[k("ctrl+g")]),
        )
        .when(When::Asking),
```

`keys.rs`: where `asking` is known (about :639), push `Action::ShowWhatIsSent { tab, sql_tab }` on a fresh press of `Command::WhatIsSent` while `asking`. Run `$C test --locked -p tabletist-core keymap::` for the conflict test.

- [ ] **Step 4: Run the tests, see them pass**

Run: `$C test --locked --lib ask_tests:: && $C test --locked -p tabletist-core keymap::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tabletist-core/src/keymap.rs src/ui/keys.rs src/ui/ask_tests.rs && git commit -m "Open What is sent? with cmd+g / ctrl+g from the Ask field"
```

### Task 6: The classic look

**Files:**
- Modify: `src/ui/ask.rs` (`context_line` at about :599, `card`/`buttons` at about :749/:840, `band` at about :380)
- Test: `src/ui/ask_tests.rs`

Board: `MacAiAskMore` panels 1–3, `MacAiStates` state 6 as amended by panel 2.

- [ ] **Step 1: Write the failing tests** (macOS look)

```rust
#[test]
fn the_context_line_offers_plus_table_and_what_is_sent() {
    let mut harness = editor(Look::macos(), Driver::Sqlite, "");
    harness.app.apply(ask_action(&harness));
    harness.settle();
    assert!(has_button(&harness, "+ table"));
    assert!(has_button(&harness, "What is sent?"));
}

#[test]
fn plus_table_adds_a_chip_and_its_x_takes_it_out() {
    // click "+ table", type "pub", Enter: an AddAskTable for publishers is
    // applied and a "publishers" chip shows; click its "Remove publishers"
    // button: RemoveAskTable, the chip is gone.
}

#[test]
fn what_is_sent_lists_what_goes_and_what_is_left_out() {
    // ShowWhatIsSent, then previewed(...) with two tables, 14 names, one
    // left out and one masked: the popover reads "Your request",
    // "The editor's script · 1 line", "Columns of book_covers (6), publishers (4)",
    // "Names of 14 other tables", "Hidden from agents: customers · left out",
    // "Masked: orders.email · name and type only, never values",
    // "Rows, column stats, results, credentials, host · never"; while
    // Reading it reads "Reading the schema…".
}

#[test]
fn copy_full_payload_copies_and_toasts() {
    // click "Copy full payload": harness.copied holds the payload, the
    // toast says "Copied the request".
}

#[test]
fn refine_on_the_card_opens_the_field_with_the_request() {
    // suggest(...), click "Refine…": the field shows the last request and
    // reads "↩ refine · esc close".
}
```

Write each body in full with the module's helpers (`says`, `has_button`, `suggest`, `answered_with`).

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked --lib ask_tests::`
Expected: FAIL.

- [ ] **Step 3: Implement**

- `context_line`: after the chips, a dashed "+ table" chip (`Frame` with a dashed-look border: the dim border colour, as the board) that opens `menu::under_id` with a filter field (`TextEdit` on a `String` kept in egui temp data under the field's id — a control's own value) and up to 12 rows from `Listed::of(workspace).known` filtered by the field, hidden tables left out (`sources.hides_by_name`), tables already in context drawn dim with "in context". ↑↓ move, ↩ adds (`AddAskTable`), Esc closes. The view receives the list through `context_of`'s closure, never `App`.
- Each added chip has a 12 px × button with accessible label "Remove {name}" that pushes `RemoveAskTable`.
- A right-aligned "What is sent?" link (`ButtonSpec` quiet/link style from Components) pushes `ShowWhatIsSent`. While `ask.sent` is `Some`, draw the popover with `menu::under_id` anchored on the link: the heading "This request will send", "≈ {tokens} tokens" (`compact_count(payload.len() / 4)`), the ✓/– rows as the board, "Copy full payload" link (`CopyAskPayload`), and on the right "Anthropic · {model}". `Reading` draws the spinner row "Reading the schema…"; `Failed` draws the failure's sentence (reuse the field's failure wording). Closing the popover (click outside, Esc) pushes `CloseWhatIsSent`.
- `buttons` on the card: "Refine…" between "Accept and run" and the spacer (`RefineAi`).
- The field's hint while `ask.refines`: "{enter} refine · {esc} close".

- [ ] **Step 4: Run them, see them pass**

Run: `$C test --locked --lib ask_tests::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/ui/ask.rs src/ui/ask_tests.rs && git commit -m "Draw + table, What is sent? and Refine in the classic look"
```

### Task 7: The Omarchy look

**Files:**
- Modify: `src/ui/ask.rs` (`terminal_rows` at about :1055, `over_line` at about :1162, `ask_line` at about :1241)
- Test: `src/ui/ask_tests.rs`

Board: `OmarchyAiMore` panels 1–3.

- [ ] **Step 1: Write the failing tests** (Omarchy look)

```rust
#[test]
fn ctrl_g_shows_what_is_sent_over_the_ask_line() {
    // ctrl+k, type "covers", ctrl+g, previewed(...): the rows over ask>
    // read "this request will send", "+ your request",
    // "+ the editor's script · 1 line", "- hidden from agents: customers · left out";
    // the keys row reads "+ add table", "y copy full payload", "esc back to ask>".
}

#[test]
fn plus_in_the_card_picks_a_table_and_y_copies() {
    // in the card: "+" opens "add table>", type "pub", enter: AddAskTable;
    // back in the card the line reads "publishers (4, added)" after the
    // next preview; "y": harness.copied holds the payload and the status
    // line says "copied the request"; "x" on an added table removes it.
}

#[test]
fn ctrl_k_over_a_block_shows_refine() {
    // suggest(...), ctrl+k: the line reads "refine>" with the last request.
}
```

Write each body in full with the module's helpers.

- [ ] **Step 2: Run them, see them fail**

Run: `$C test --locked --lib ask_tests::`
Expected: FAIL.

- [ ] **Step 3: Implement**

- `Over::Sent { … }` beside `Over::Lines`: the card over the `ask>` line, accent outline, the rows as the board with `+`/`-` marks in green/dim, and a keys row (`terminal_dialog::keys`). While it shows, the card reads its keys (fresh presses) before `field_keys`: `+` opens the picker, `y` pushes `CopyAskPayload`, `x` on the selected added table pushes `RemoveAskTable` (the card keeps a selected row among the added tables, moved with `ctrl+n`/`ctrl+p`), `esc` pushes `CloseWhatIsSent` and gives the keyboard back to the field.
- The picker: an `add table>` line with its own `TextEdit` (temp data), rows as the classic menu's, `ctrl+n`/`ctrl+p` move, `enter` adds and returns to the card (which asks for a new preview: `ShowWhatIsSent` again), `esc` returns to the card.
- `ask_line`: the prompt is `refine>` while `ask.refines`.

- [ ] **Step 4: Run them, see them pass**

Run: `$C test --locked --lib ask_tests::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/ui/ask.rs src/ui/ask_tests.rs && git commit -m "Ask in the Omarchy look: what is sent, add table and refine"
```

### Task 8: The Log's Assistant rows

**Files:**
- Modify: `src/ui/agents.rs` (the list at about :1310–1450, `log_pane` at about :1526, `log_facts` at about :1637)
- Test: `src/ui/agents_tests.rs` (helpers `log_asked`, `log_answered`, `on_the_log`)

Board: `MacAiAskMore` panel 4, `OmarchyAiMore` panel 4.

- [ ] **Step 1: Write the failing tests** (both looks)

```rust
#[test]
fn an_assistant_row_shows_its_words_and_its_pane_its_facts() {
    for look in looks() {
        let mut harness = on_the_log(look);
        log_answered(&mut harness, page_of(vec![assistant_entry()]));
        // the list's Request column shows "ebook covers per publisher";
        // selecting it shows the SQL, "Columns sent book_covers, publishers",
        // "Names beside 14", "Masked orders.email", "Tokens 0.9K in · 0.2K out",
        // "Took 1.8 s" and "The editor's script and the schema text are not logged."
    }
}
```

`assistant_entry()` builds an `Entry` as Task 3's `entry` does (agent "Assistant", tool "ask", request, sql, params JSON).

- [ ] **Step 2: Run it, see it fail**

Run: `$C test --locked --lib agents_tests::an_assistant_row`
Expected: FAIL.

- [ ] **Step 3: Implement**

- The list's Request cell: for `tool == "ask"` the `request`, else as today (sql, else request).
- `log_pane`/`log_facts`: for `tool == "ask"`, read `params` as JSON (a parse failure shows no facts, never panics): "Columns sent" (`tables` joined), "Names beside", "Masked" (from `masked`), "Tokens" (`compact_count` in/out, the footer's form), "Took"; then the line "The editor's script and the schema text are not logged." and "Open in SQL editor" when `sql` is `Some`. Leave out Params, Ran as and the run_query line for these rows.
- The terminal look's pane follows the board's panel 4 in its own type.

- [ ] **Step 4: Run it, see it pass**

Run: `$C test --locked --lib agents_tests::`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add src/ui/agents.rs src/ui/agents_tests.rs && git commit -m "Show the assistant's requests in the Agents tab's Log"
```

### Task 9: The pages, the strings, the canvas and the checks

- [ ] `docs/src/content/docs/sql-editor.md`: "What is sent?" (what it lists, that it is exact, Copy full payload, ⌘G / ctrl+g), "+ table", Refine. `keyboard-shortcuts.md` and `omarchy-keys.md`: `what_is_sent`, the card's keys, ctrl+k over a block. `agents.md` (or the page that covers the Log): Assistant rows, what they keep and what they do not.
- [ ] `assets/i18n/update.sh`, then the Russian and pt-BR strings for every new msgid (marked for native review in the PR).
- [ ] Bring `MacAiAskMore`/`OmarchyAiMore` in line with anything the build changed, and list it in the PR as a departure.
- [ ] The four checks, `assets/i18n/update.sh --check`, `cd docs && npm run check`, the `shots` feature build.
- [ ] Render both looks headless on the Bookshop demo data, light and dark, and compare with the boards by eye. Nothing of that is committed.
- [ ] Commit: `git add -A docs assets && git commit -m "Describe What is sent?, + table, Refine and the Log's Assistant rows"`.

## Self-review notes

- Spec coverage: "+ table" and "What is sent?" on the Context line (Tasks 4, 6, 7); Refine… (4, 6, 7); the popover's list and Copy full payload (1, 2, 6, 7); "a row in the Agents tab's Log under Assistant" with "exactly what was attached" — the facts of what was attached, not the script or schema text, as decided (3, 8).
- Types: `Previewed` (Task 2) is held in `WhatIsSent::Shown` (Task 4) and read by Tasks 6–7; `AskJob.log`/`.connection` (Task 3) are filled in `send_ask` and the shared `job()` (Task 4); `AskFailure::Refused` (Task 3) is shown as `Schema` is.
- Open for the implementer: the exact helper names in each test module (named here by what they do); check them before writing the tests.
