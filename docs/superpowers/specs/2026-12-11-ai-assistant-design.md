# The AI assistant

An assistant inside Tabletist that writes SQL from plain language, explains
an error, and says what a query plan means. It uses the person's own
provider account: the app talks to the provider directly and Tabletist runs
no server in between. It proposes and the person decides: nothing it writes
runs by itself, and what leaves the machine is shown before it leaves.

This spec covers the whole design and splits it into runs. Run 1 is the
first to be planned: the provider key, and Ask in the SQL editor with the
schema only.

## What exists

- The keymap already holds the assistant's commands, marked reserved
  (`crates/tabletist-core/src/keymap.rs`): `AskAi` (⌘K, Omarchy `ctrl+k`,
  in the SQL editor), `AcceptAi` (Tab), `AcceptAiAndRun` (⌘↩ / `ctrl+enter`)
  and `DiscardAi` (Esc), the last three while a suggestion shows
  (`When::Suggestion`). In the Omarchy look `ctrl+k` from Results is
  `PaneUp`, which gives the keyboard back to the script.
- Secrets live in the system keyring (`secrets.rs`), and a connection's
  password can come from a command (`password_command.rs`, spec
  2026-12-02).
- The managed policy (`managed.rs`, spec 2026-10-15) hides tables from
  agents and masks columns: `[agents]`, and `[[rules]]` with `hidden`,
  `masked` and `visible_only`.
- The MCP server (`crates/tabletist-mcp`) logs every agent call; the Agents
  tab shows that Log.
- Each connection has an environment (`env.rs`): Local, Dev, Staging,
  Production or None.
- The plan tree (spec 2026-12-07) draws PostgreSQL plans in Results. Its
  Tips, AI card and Compare were left out, each for its own issue.
- `ureq` on rustls is in the tree for the update check. There is no
  official Rust SDK for the provider.
- The Settings boards list "AI assistant" in their nav; the code's nav has
  no such pane yet. It has Agents (the MCP server), which the boards' nav
  leaves out. Both looks keep settings in `settings.toml`.

## The design canvas

On the Agents and AI page, redrawn 2026-12-11:

- **macOS – Ask** (`MacAiAsk`) and its dark twin (`MacAiAskDark`).
- **macOS – Plan in plain words** (`MacAiExplain`).
- **macOS – AI assistant states** (`MacAiStates`): nine states.
- **Omarchy – AI assistant** (`OmarchyAi`) and **Omarchy – AI assistant
  states** (`OmarchyAiStates`).

On the Settings page: **macOS – AI assistant settings** (`MacAiSettings`)
and **Omarchy – AI assistant settings** (`OmarchyAiSettings`).

The boards were checked by reading their markup, not by looking at them
rendered.

## The design

### The provider and the key

- One provider: Anthropic, with the person's own API key. OpenAI and local
  models show as "Coming soon". A Claude subscription cannot sign in here
  (Decision 1).
- The assistant is off until a key is set. ⌘K before that shows the
  "Not set up" state: one line on what it does, "Set up AI…" which opens
  Settings › AI assistant, and "Not now".
- Settings › AI assistant: the provider, the API key field with **Test**,
  and the model ("Provider default" unless changed). The key is stored in
  the keyring, never in a file. Test sends the smallest request the
  provider takes and shows "Works" or the provider's error.
- Omarchy: the same rows, and `[ai]` in `settings.toml` with `enabled`,
  `provider`, `model` and `api_key = "keyring"`. `api_key = "command"`
  with `api_key_command = [...]` reads the key from a command, as a
  connection's password does.

### Ask (⌘K in the SQL editor)

- ⌘K, or the toolbar's **Ask** button, opens a one-line field over the
  editor: "Describe the query you want…". Enter sends, Esc closes.
- Under the field, a Context line: the tables whose schema will be sent
  (the ones the script names, and the ones the request names), "+ table"
  to add one, and "What is sent?".
- The answer lands in the editor as a green block under the script, which
  stays untouched. Beside it: one sentence on what the query does, and
  what was assumed ("last 90 days" → `created_at`). A value the assistant
  could not know is marked a guess: values are not sent.
- **Accept** (Tab) keeps the block as ordinary text. **Accept and run**
  (⌘↩) keeps it and runs it as anything typed runs: the same read-only
  transaction, limit and timeout. **Refine…** reopens the field with the
  block as context. **Discard** (Esc) removes it.
- The footer names the provider, what was sent, the tokens in and out and
  the time taken.
- Ask covers PostgreSQL, MySQL, MariaDB, SQLite, BigQuery and files
  (DuckDB), each told its own dialect. Redis has no Ask.

### States

1. **Not set up**: above.
2. **Needs a choice**: when the schema is ambiguous the assistant asks
   ("Published" could mean two columns) and the person picks; the pick is
   remembered for the connection.
3. **Request changes data**: the statement is inserted into the editor and
   "Accept and run" is off. **Preview rows** runs a `SELECT` with the same
   `WHERE`, only when pressed, in the read-only transaction; its rows are
   not sent. Whether a statement changes data is not decided by its name
   (Decision 5): the answer carries the assistant's own flag, which only
   switches off a button, and the server's read-only transaction is what
   refuses a write.
4. **Generated SQL failed**: one automatic retry with the error's code and
   message, shown as a diff; nothing re-runs until accepted.
5. **Explain an error**: for the person's own SQL, an Explain button on the
   error in the Messages pane; the answer is a sentence and a diff, with
   **Apply fix** and **Dismiss**.
6. **What is sent?**: a popover listing the prompt, the tables whose schema
   goes, and what is left out and why (hidden tables, masked columns,
   results, credentials), with "Copy full payload".
7. **Production asks first**: on a production connection every request
   shows what it will send and waits for **Send**, unless turned off in
   Settings.
8. **Turned off by policy**: the Ask button stays, disabled, with the
   policy as its tooltip.
9. **By engine**: as listed under Ask and under the plan.

### A plan in plain words

- PostgreSQL only, where the plan tree is. An **In plain words** button
  in the plan's bar, before Copy plan. Nothing is sent until it is
  pressed.
- The answer is a band between the summary strip and the tree: what the
  plan does, where the time goes, and at most one suggestion. An index
  suggestion has "Insert CREATE INDEX into the editor"; it is never run
  from here.
- Sent: the plan and the schema of the tables it names. No rows.

### What may be sent

- **Schema** (tables, columns, types, keys), the request as typed and
  **the whole script in the editor** are what Ask sends by default
  (decision 6). The script goes as it stands: a value or a name written
  in it goes with it, a hidden table's name and a masked column's value
  among them.
- **Query plans** and **error text** are sent when the person asks about
  one. On production, literal values in a plan and quoted values in an
  error are replaced with `$1, $2…` before sending.
- **Column stats** and **sample rows** are real data. They are off
  everywhere, can be turned on for one connection (Edit connection ›
  Agents), and never on production.
- **Never sent**: passwords, hosts, connection strings, query results,
  tables hidden from agents, and the values of masked columns (a masked
  column's name and type are sent). The same hidden and masked rules that
  bind agents bind the assistant; one function builds the payload and
  applies them. They bind what the app reads from the database, not what
  the person wrote in the request or the script.
- Every request, with exactly what was attached, is a row in the Agents
  tab's Log under "Assistant".
- The managed policy can turn the assistant off for a rule, or cap what is
  sent: `[assistant] allowed = false`, and `send_max = "schema" | "plans"
  | "stats" | "rows"`. Nobody can raise it in the app.

## Architecture

- **`tabletist-core::assistant`** (new): the payload builder (schema of
  the chosen tables, after the hidden and masked rules), the request and
  answer types, and the redaction of literals. Pure, so it is tested
  without a network.
- **The provider client** (new, in the backend): one `POST /v1/messages`
  over `ureq`, on the backend's runtime so the window never waits. The
  answer is asked for as structured output (the SQL, the sentence, the
  assumptions, a question when a choice is needed, and the changes-data
  flag), and the system prompt with the schema is cached between requests.
  A refusal and a cut-off answer are told apart from an error. The request
  shape is taken from the provider's current documentation when the plan
  is written, not from memory.
- **The key**: read from the keyring, or from the command, by the backend
  at request time; the UI never holds it.
- **The UI**: the Ask field and the suggestion block in the SQL editor
  (`When::Suggestion` and the reserved commands come into use), the
  Settings page in both looks, and later the Messages button and the
  plan's band.
- **The Log**: one more kind of row beside agents' calls.

## Errors

- No key, a refused key, no network, a rate limit, a refusal and an answer
  that is not the asked shape each get their own sentence in the Ask field
  with the provider's raw message under it. The script is never touched by
  a failed request.
- A request can be cancelled with Esc while it waits.

## Testing

- The payload builder: a hidden table is left out, a masked column goes as
  name and type, nothing but the schema goes by default, literals are
  replaced on production.
- The client against a local stub server: the answer's shapes, each error,
  a cancel.
- The editor: the block lands, Accept, Accept and run, Discard, and the
  off button for a statement that changes data.
- Settings: the key goes to the keyring and never to the file.
- No design or pixel checks. No test calls the real provider.

## Run 2: needs a choice, changes data, the retry

Boards: **macOS – Ask, run 2** (`MacAiRun2`) and **Omarchy – AI assistant,
run 2** (`OmarchyAiRun2`), drawn 2026-12-14 on the build after PR 462
(canvas version 296); cards 2-4 of `MacAiStates` and 2-3 of
`OmarchyAiStates` follow them. Three PRs, one per state (decision 12).

### 2a. Needs a choice

- The answer's shape gains `phrase`, `question` and `choices` (each a
  `reading`, such as `book_editions.published_on`, and a `note`). They
  are empty unless the request reads two or more ways in this schema;
  then `sql` is empty too. An answer with a question and fewer than two
  choices is shown as an answer with no statement.
- The question shows where the answer card would, under the field, and
  nothing lands in the script. Classic: the question, one row per
  choice with a radio, **Continue** (↩), **Refine…** (⌘K), "Remembered
  for this connection", **Discard** (esc); ↑↓ choose. Omarchy: a card
  over the `ask>` line with the keys `j/k choose`, `enter continue`,
  `ctrl+k refine`, `esc drop`; the card holds the keyboard, as What is
  sent? does.
- Continue sends the same request again with the pick, and remembers
  the pick for the connection: the phrase and the reading, a new pick
  for the same phrase replacing the old. Esc drops the question and
  leaves the field with its line. Refine… puts the caret back in the
  field.
- Remembered readings are kept per saved connection in
  `assistant_readings.json` in the state directory (decision 9), never
  in `settings.toml` or `connections.toml`. A connection that is not
  saved keeps them while the app runs. Deleting a connection deletes
  its readings.
- They go with every later request on that connection, in the user
  message before the request ("Known readings"), and the instructions
  say to follow them and not to ask about them again. They are words
  the person chose, never values read from the database.
- An Assumed chip whose phrase is a remembered one is marked
  "remembered" and has a × that forgets it (classic). What is sent?
  lists "Remembered readings: N"; in Omarchy its `f` forgets the
  connection's readings. No confirmation: the next ambiguous request
  asks again.
- A request answered with a question is a Log row like any other, its
  result `question`.

### 2b. Request changes data, with Preview rows

- The answer's shape gains `preview`: a `SELECT` with the same `WHERE`
  as the statement, written by the assistant when `changes_data` is set
  (decision 11). The app never reads the statement to make one, and
  whether a statement changes data is still the answer's flag alone.
- The card of a flagged block shows "Changes data." with what is off:
  Accept and run, and Run and Run all leaving the block out (as built).
  **Preview rows** (⌥⌘↩, Omarchy `alt+enter`, decision 10) sits beside
  Accept and shows only when the answer has a preview.
- Preview rows runs the preview only when pressed, in a read-only
  transaction whatever the tab's switch says, with the tab's limit and
  timeout. Its rows show in the tab's Results, labelled Preview, with
  "N rows the statement would touch · read-only · not sent". The block
  stays waiting. The rows are never sent; the Log records that a
  preview ran, not its rows.

### 2c. The retry after a failure

- When a statement that **Accept and run** ran fails with a database
  error, the statement and the error's code and message go back once,
  with the same context (request, script, schema, readings). The answer
  shows as a diff against the block: the line that ran in red, the fix
  in green. **Accept fix** (Tab), **Accept and run** (⌘↩), **Refine…**,
  **Keep mine** (esc), which leaves the statement as it ran.
- Nothing re-runs until accepted. At most one retry per answer: a fix
  that fails too says "The fix failed too" and offers Refine….
- No retry for SQL the person ran with Run or edited, for a cancel or a
  timeout, or for a flagged block (never run by Accept and run).
- Each retry is a Log row, tool `fix`, with the error's code.
- The error's message can quote a value; until run 4's redaction it is
  sent as the server wrote it (see the run 2c plan for whether
  production waits for that).

## Runs

1. **The key and Ask.** Settings › AI assistant in both looks (provider,
   key, Test, model), the not-set-up state, Ask with the schema only on
   the six engines, the suggestion block and its four commands, "What is
   sent?", and the Log rows. Likely two PRs: the key and settings, then
   Ask.
2. **Needs a choice, request changes data with Preview rows, the retry
   after a failure.**
3. **Explain an error.**
4. **A plan in plain words** (PostgreSQL), with the redaction of literals.
5. **Production asks first, and the managed policy's keys.**
6. **Column stats and sample rows per connection.**

Each run ships alone and gets its own plan.

## Notes

1. **The five choices once open here are answered**: see decision 7.
2. **The Ask board's right-hand "Assistant · this tab only" panel** (the
   thread of earlier requests with "Try next") is on `MacAiAsk` and in no
   run above. It is left for after run 6 unless Igor wants it sooner.
3. **Omarchy keys are not settled.** The boards use `a` (in plain words,
   explain an error), `i` (insert create index), `p` (preview rows), `?`
   (what is sent) and `t` (test key). Known clashes: `?` is Help
   everywhere, `a` is "show all rows" in the SQL editor when rows were
   cut, `i` and `p` edit and put in the grid. Each run's plan picks free
   keys and the boards follow. Run 2's are settled (decision 10): the
   editor is vim in Omarchy, so a letter there is taken; Preview rows is
   `alt+enter`, and the choice card's `j/k` are its own.
4. **Run order against the MCP work.** MCP's remaining order (masked
   columns, the Log view, approved writes) is not changed by this spec.
   The payload builder needs the masked rules to be in force for the
   assistant from run 1.

## Decisions

1. **The provider key is an API key; a Claude subscription is not a way
   in.** Rationale: Igor, 2026-12-11, after asking whether a subscription
   could be used: "Let's start with the API key first". A provider that
   runs the person's own Claude Code may be added later.
2. **The design starts on the canvas, in both looks, before this spec.**
   Rationale: Igor ("Yes start on the canvas").
3. **The assistant's boards were redrawn to the review's findings**: the
   hidden and masked rules bind the assistant, the plan board sits on the
   shipped tree, error text is listed among what is sent, one Log, the
   Omarchy settings in `settings.toml`. Rationale: Igor ("Redraw").
4. **Read-only is the server's to enforce.** A generated statement runs,
   when the person runs it, in the same read-only transaction as anything
   typed. Rationale: standing rule; the app never leans on a classifier.
5. **Nothing here decides by a statement's name.** Rationale: Igor,
   2026-11-11: "We will not rely on statement names. Never."
6. **Ask sends the whole script in the editor with the request.** A value
   the script holds goes with it; the hidden and masked rules bind the
   schema, not the script. Rationale: Igor, 2026-12-13, "Keep sending it",
   to a review of PR 447 that asked for the script to stay local unless
   opted in.
7. **The five open choices are settled as drawn.** Schema only by
   default, with column stats and sample rows turned on per connection
   and never on production; assistant requests are rows in the Agents
   tab's one Log; the managed policy gains `[assistant] allowed` and
   `send_max` (run 5); Redis has no Ask, and the plan in plain words is
   PostgreSQL only; "Accept and run" is offered for reads. Rationale:
   Igor, 2026-12-13, yes to each after PR 447 merged.
8. **PR 447's thirteen departures from the boards are kept, and the
   boards follow the build.** In short: the names of the schema's other
   tables (up to 200, hidden ones left out) go with every request; the
   Log rows and "What is sent?" wait for 1c; "Accept and run", Run and
   Run all leave out a block whose answer flags `changes_data`; typing
   in the script accepts a block, undo ends it; Omarchy's ctrl+k does
   nothing while a block shows, and opens `ask>` in every mode while the
   assistant is on; requests use `max_tokens` 8000, a 120 s timeout, no
   `effort` and no `thinking`; the keys file may rebind `ask_ai` only;
   "Ask AI" sits in the native menu after Format SQL; the classic and
   Omarchy details listed in PR 447 (Ask after Run all, "Tab", "1.2K",
   13 px field, "writing… esc cancel", Enter opening Settings, no
   "Rules." note; the sentence's own case, the not-set-up text over
   `ask>`, `sent:` counting table names, the absolute `+ N`); the
   Context line's "about N table names" while a hidden or masked rule is
   in force; an answer never takes the keyboard from another field.
   Rationale: Igor, 2026-12-13, "Keep it" to each.
9. **A remembered pick is kept per saved connection in the state
   directory** (`assistant_readings.json`, as `table_lists.json` keeps
   how each connection lists its tables), shown as a "remembered" chip
   where an answer uses it, with × to forget it, and listed in What is
   sent? (Omarchy `f` there forgets them). Rationale: Igor, 2026-12-14,
   the recommended choice.
10. **Preview rows is ⌥⌘↩ in the classic look and `alt+enter` in
    Omarchy**, while a flagged block shows: ⇧⌘↩ is Run all, and vim
    holds `p`, `a` and `i`. Rationale: Igor, 2026-12-14.
11. **The assistant writes the preview `SELECT` in its answer**; the app
    never cuts a `WHERE` out of a statement. The read-only transaction
    still refuses anything that is not a read. Rationale: Igor,
    2026-12-14, keeping decision 5.
12. **Run 2 ships as three PRs**: 2a needs a choice, 2b changes data with
    Preview rows, 2c the retry. Each gets its plan when the one before
    it merges. Rationale: Igor, 2026-12-14, as 1c did.
