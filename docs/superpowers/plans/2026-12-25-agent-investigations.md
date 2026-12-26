# Agent investigations and desktop replay: plan

**Goal:** a person finds an agent's call by its reference, sees it with its
investigation, and deliberately runs it again under current program rights.

**Architecture:** a `tracked` request wraps today's requests at wire
revision 4, behind an advertised feature. The log of calls gains four
nullable columns and a keyed seal. Replay rebuilds the original request in
the backend and sends it through the same restricted function a command
line's request takes.

**Tech stack:** Rust, serde, rusqlite, hmac and sha2 (already in core),
egui, clap, and `ring`, which is in `Cargo.lock` already and becomes a direct
dependency of core.

The design is `docs/superpowers/specs/2026-12-25-agent-investigations-design.md`,
cited as §n. Batches run in order on `phase4-5-agent-experience`, one
implementer, local focused commits, a review gate after each. Test first:
write the named test, see it fail for the stated reason, make it pass.

## Rules for every batch

```sh
cd /home/igor/Work/tabletist/.claude/worktrees/phase4-5-agent-experience
export CARGO_TARGET_DIR=$PWD/target
LOCK=/tmp/tabletist-parallel.oruImNf6/build.lock
cargo test --locked -p tabletist-access            # focused, while working
cargo fmt --all --check
flock "$LOCK" cargo clippy --locked --workspace --all-targets -- -D warnings
flock "$LOCK" cargo test --locked --workspace --all-targets
flock "$LOCK" env RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

`cargo` is `~/.cargo/bin/cargo`. Take the lock per command, never while
waiting for review. Server tests use containers of this phase's own names
and dynamic ports; a report says which suites ran and which skipped.
`Cargo.lock` gains one line, core's `ring`. No shared config, packaging or Redis change. No push.

## Batch 1: references, investigations, the log and the seal

D8 as §7 settles it: the owner's setting is added here, its control in
batch 3.

**1.1 Names.** Create `crates/tabletist-access/src/tracked.rs`; export it in
`lib.rs`.

```rust
pub struct Reference(String);        // "call_" + 32 lowercase hex
impl Reference { pub fn new() -> Self; pub fn parse(text: &str) -> Option<Self>; pub fn as_str(&self) -> &str; }
pub struct Investigation(String);    // 1..=64, [A-Za-z0-9][A-Za-z0-9._-]*
impl Investigation { pub fn parse(text: &str) -> Option<Self>; pub fn as_str(&self) -> &str; }
```

Both deserialize through `parse`. Tests in the module:
`a_reference_is_random_and_read_strictly`,
`a_label_is_short_ascii_and_nothing_else` (empty, 65 characters, space,
newline, U+202E, Cyrillic, leading dot).

- [ ] Tests, code, commit `Name calls and investigations`.

**1.2 Wire and gate.** Modify `wire.rs`, `requests.rs`, `endpoint.rs`,
`backend/agents/listen.rs`, `core/src/cli.rs`, and the matches on
`Answer::Cli` in `endpoint/reach.rs`. Types as in §5. `requests::run` answers
`Request::Tracked` as unreadable: the service takes it apart first.

In `cli.rs`, after the revision arm:

```rust
crate::endpoint::Answer::Cli { protocol, ref features, .. }
    if protocol == wire::PROTOCOL
        && matches!(request, Request::Tracked(_))
        && !features.iter().any(|name| name == wire::TRACKED_CALLS) =>
{
    return Outcome::Broke(Failed::new("app_too_old", TOO_OLD_TO_TRACK));
}
```

Tests: `wire.rs` `a_request_without_flags_is_written_as_before` (golden
lines for each request and response), `tracked_is_read_strictly` (nested,
unknown field, duplicate key, `propose` inside); `endpoint.rs`
`an_older_command_line_reads_an_answer_with_features`; `cli.rs`
`an_app_without_the_feature_is_never_sent_a_tracked_request` (a fake app of
revision 4 without features records the bytes it gets: none) and
`an_app_of_revision_4_still_answers_untracked_requests`.

- [ ] Tests, code, commit `Carry tracked calls behind an advertised feature`.

**1.3 Log.** Modify `log.rs`. `Entry` gains `reference`, `investigation`,
`replay`, `seal`, all `Option<String>` (its `Default` keeps most callers
unchanged). `Log` keeps whether its file has the columns; `insert`, `COLUMNS`
and `entry_at` follow it. Add:

```rust
fn add_tracking(connection: &mut Connection) -> Result<(), rusqlite::Error>;   // §6
pub async fn by_reference(&self, reference: &Reference) -> Result<Option<Logged>, LogError>;
pub async fn investigations(&self, connection: Option<String>, limit: u32) -> Result<Groups, LogError>;
// LogFilter: + investigation: Option<String>, + reference: Option<Reference>
// Page: + elsewhere: bool   (the reference is on another connection)
```

An entry with tracking on a file without the columns is an error, not a row
without them. Tests, beside the present ones in `log.rs`:
`a_log_of_an_older_version_gains_the_columns_and_keeps_its_calls`,
`an_older_app_reads_writes_and_prunes_a_migrated_log` (its literal SQL, kept
in the test), `two_openers_add_the_columns_once`,
`a_log_read_without_the_columns_is_not_changed` (bytes compared),
`a_migration_that_fails_leaves_the_log_in_use`,
`the_shared_log_is_not_migrated`,
`many_writers_each_get_their_own_reference`,
`retention_takes_the_reference_with_the_call`,
`a_label_on_two_connections_is_two_groups`,
`a_reference_elsewhere_is_said_and_not_shown`,
`the_search_uses_the_indexes` (`EXPLAIN QUERY PLAN`).

- [ ] Tests, code, commit `Keep references and investigations in the log of calls`.

**1.4 Schema context and target.** Add to `Connection` in `tabletist-db`
`pub async fn schema_context(&self) -> Result<Option<String>>`, matched over
every engine as in §8, and to `gateway::Session` a method of that name.
`Listed` gains `target: Option<String>`, the digest of `Target`; `None` in
the standalone gateway, for Redis and for an unresolved target. Core sets it
where it builds `Listed`, from a digest on `Agentable` made in
`backend::agentable`.

Tests: `tabletist-db` unit tests for SQLite and DuckDB, and in the
PostgreSQL and MySQL suites `the_schema_context_follows_the_role_s_search_path`
and `the_schema_context_is_the_database`; `backend/agents.rs`
`a_connection_that_reaches_elsewhere_has_another_target`.

- [ ] Tests, code, commit `Say what a read's names resolve against`.

**1.5 The owner's setting.** `mcp.keep_published_values` in core's
`settings.rs`, a bool, `false`, read and written as `mcp.notify` is, with its
row in `settings-file.md`. `AgentsCommand::KeepValues(bool)` tells the
backend at the start and on a change. Test:
`published_values_are_kept_only_once_the_owner_says_so`.

**1.6 Seal and issue.** In `tracked.rs`:

```rust
pub struct Sealed { pub replay: String, pub seal: String }
pub struct Answered<'a> { /* private: only the service makes one */ }
pub trait Sealer: Send + Sync {
    fn seal<'a>(&'a self, call: Answered<'a>)
        -> Pin<Box<dyn Future<Output = Result<Sealed, Withheld>> + Send + 'a>>;
}
pub struct Pins { pub target: Option<String>, pub schema: Option<String>, pub asked: Asked, pub values: Option<Values> }
pub enum Withheld { NotAsked, NotAllowed, NoKey, Cut, Target, Schema }
```

`Service::with_sealer(…, Arc<dyn Sealer>)`. `Note` gains `tracked: bool`,
which `requests::run_by` sets, and `pins: Option<Pins>`, which the shared
read `operations::read_in` fills where it is set, so MCP's callers do not
change and an untracked call asks the database nothing more. Replay (batch 4)
adds the context it expects the same way. `cli_call` takes
`Tracked` apart, records with it, and wraps the answer once `record`
returned the row. `record` returns whether it was written.

Core: create `crates/tabletist-core/src/backend/agents/seal.rs` with
`CallSeal { keyring, account, keep_values }`, `seal` and
`open(&Entry) -> Result<OpenedCall, NotOpened>`; add
`secrets::calls_account(state)`.

Tests: `tests/tracked.rs` (new, access)
`two_sessions_share_an_investigation_and_not_a_reference`,
`a_call_that_is_not_logged_has_no_reference`,
`a_refused_call_has_a_reference_and_is_not_replayable`,
`a_run_s_values_are_offered_only_with_a_reference`,
`a_published_run_never_logs_its_sql`,
`cut_values_are_not_replayable`,
`an_untracked_call_asks_the_database_nothing_more`,
`no_request_reads_a_reference_back`; `seal.rs`
`a_seal_holds_across_a_restart`,
`any_changed_field_breaks_the_seal` (each field in turn, null against
empty), `without_a_keyring_nothing_is_sealed`,
`published_values_are_kept_encrypted_and_only_when_allowed`,
`values_moved_to_another_call_do_not_open`,
`turning_the_setting_off_closes_what_was_kept`,
`the_key_is_not_the_endpoint_s`; `backend/agents.rs`
`the_app_s_log_names_no_label_or_reference`.

- [ ] Tests, code, commit `Issue references once a call is in the log`.

## Batch 2: the command line

**2.1 Flags.** Modify `commands.rs`, `dispatch.rs`, `front.rs`, `help.rs`,
`output.rs`, `standalone.rs` in `crates/tabletist-cli/src`. `Tracking {
investigation, reference }` is flattened into the seven commands of §4;
`compact` goes in `Common`. `Invocation` gains `tracking` and `compact`;
`front::asked` wraps the last request only. `output::write` takes the call
and the form.

Tests: `front.rs` `only_the_run_is_tracked_not_its_inspect`; `output.rs`
`the_reference_is_where_each_format_has_room`,
`a_call_not_recorded_is_said_and_keeps_its_exit_code`,
`a_refusal_keeps_its_error_and_names_its_call`; `tests/cli.rs`
`a_bad_label_ends_with_exit_2_before_the_app_is_asked`,
`two_processes_in_one_investigation_are_both_logged`,
`help_and_completions_name_the_new_flags`; `standalone.rs`
`references_are_refused_before_a_profile_is_read`.

- [ ] Tests, code, commit `Add --investigation and --reference`.

**2.2 Compact.** In `output.rs`, `rows_compact`, `described_compact` and a
one-line writer for the rest (§11).

Tests: `compact_rows_are_the_full_forms_bytes` (duplicate names, null against empty,
19-digit integer, `170.920`, masked, cut, binary, both kinds of truncation:
rebuilt and compared with the full form),
`compact_descriptions_say_what_the_full_form_says`,
`compact_takes_json_alone`, `the_default_forms_are_unchanged` (golden files,
`eol=lf` in `.gitattributes`), `compact_is_smaller_on_the_bookshop`: prints
bytes for each fixture, asserts compact is smaller for all and that the
`orders` description is at most 60% of the full form. If measurement
misses that, report the figure; do not tune the fixture.
`tests/cli.rs` `an_app_without_the_feature_is_asked_nothing_for_a_tracked_run`; the standalone suite
`compact_works_standalone`.

- [ ] Tests, code, commit `Add --compact`.

## Batch 3: finding calls in Agents

Existing patterns, checked headless in both looks (§10). The owner's setting
of 1.5 gets its control in Settings › Agents here, off, in all looks.

Modify `crates/tabletist-core/src/model.rs` (`AgentsLog`,
`AgentsLogFilter::{Investigation, Reference}`, `LogShows::{Calls,
Investigations}`), `backend/agents.rs` (`ReadLog`, new `ReadInvestigations`,
`fields` for the export), `keymap.rs` (`CopyCallReference`,
`ToggleInvestigations`, `ReplayAgentsLogCall`), `src/app.rs`,
`src/ui/agents.rs`, `src/ui/keys.rs`.

Tests, `src/ui/agents_tests.rs` in all four looks unless said:
`a_pasted_reference_finds_its_call_and_runs_nothing`,
`a_reference_on_another_connection_offers_all_connections`,
`investigations_name_their_connection_when_names_are_the_same`,
`opening_an_investigation_keeps_the_other_filters`,
`copy_reference_copies_the_reference_alone`,
`calls_without_a_reference_look_as_they_did`,
`the_new_controls_are_reached_by_the_keyboard`; `backend/agents.rs`
`an_export_ends_with_reference_and_label_and_has_no_seal`; the keymap's own
conflict tests cover the new rows.

- [ ] Tests, code, `assets/i18n/update.sh`, commit `Find calls by reference and investigation`.

## Batch 4: replay

**4.1 Backend.** Create
`crates/tabletist-core/src/backend/agents/replay.rs`:

```rust
pub enum Unavailable { NotInLog, NotReplayable, NoAnswer, NotAsked, NotAllowed, NoKey, ValuesCut, Unverified,
    AccessOff, ConnectionGone, NotAllowed, TargetChanged, ContextChanged, PublicationChanged }
pub struct Replayable { /* what the tab shows: no SQL for a run */ }
// AgentsCommand: ReplayCheck { asked, reference }, Replay { asked, reference }, CancelReplay { asked }
// AgentsEvent:   ReplayChecked { asked, result }, Replayed { asked, result, logged }
fn request_of(entry: &Entry, pins: &Pins, name: &str) -> Result<Request, Unavailable>;
```

following §9 step by step. `request_of` reads values from raw JSON text
(§8). The run goes through `requests::run_by` on the live gateway, with the
context it expects in its `Note`. `Unavailable` has no catch-all arm.

Tests in `replay.rs`, on the SQLite Bookshop:
`a_replay_answers_what_the_command_line_is_answered` (rows and columns equal
to a real CLI answer, masks included),
`every_value_comes_back_exactly` (`i64::MIN`, `i64::MAX`, `0.1`,
`5e-324`, `f64::MAX`, `-0.0`, null, `"1"` against `1`, a 40-digit decimal
as text), `a_value_that_cannot_be_sent_is_not_replayed`,
`a_mask_added_since_applies`, `a_table_hidden_since_is_refused`,
`lower_limits_since_apply_and_higher_ones_do_not`,
`access_withdrawn_or_off_blocks_it`,
`access_withdrawn_while_it_runs_ends_it`,
`another_target_under_the_same_name_is_refused`,
`a_renamed_connection_is_still_its_own`,
`a_publication_replaced_or_withdrawn_is_refused`,
`a_row_written_by_hand_is_not_replayed`, `an_edited_row_is_not_replayed`,
`an_expired_call_is_not_found`, `a_call_of_an_older_log_is_not_replayable`,
`proposals_asks_and_replays_are_never_replayable`,
`a_cancel_stops_it_at_the_database`,
`a_replay_is_logged_without_its_sql`,
`a_check_opens_no_database`. PostgreSQL suite:
`a_changed_search_path_is_refused`.

- [ ] Tests, code, commit `Replay a call through the programs' own path`.

**4.2 Tab.** `Tab::Replay(Box<ReplayTab>)` in `model.rs`; create
`src/app/replay.rs` and `src/ui/replay.rs`; `When::Replay`, `RunReplay` and
`CancelReplay` in `keymap.rs`. Every `match` on `Tab` gets its own arm;
those in `scripts.rs`, `session.rs` and closed tabs keep nothing. **Edit a
copy** opens the statement alone, without its values.

Tests, `src/ui/replay_tests.rs` (new):
`opening_focusing_and_pasting_run_nothing`,
`run_statement_does_nothing_on_a_replay`,
`a_published_run_shows_no_sql` (every label and accessible name),
`each_reason_is_said` (all of `Unavailable`),
`edit_a_copy_is_an_ordinary_editor_without_the_reference`,
`closing_the_tab_cancels`, `the_keyboard_runs_and_cancels_in_every_look`,
`focus_starts_on_the_heading`; `src/app/replay.rs`
`nothing_of_a_replay_is_kept` (scripts, relaunch, closed tabs, history and
`Debug` searched for a marker) and `ask_is_sent_nothing_of_a_replay`.

- [ ] Tests, code, `assets/i18n/update.sh`, commit `Add the replay tab`.

## Batch 5: the whole path, docs and translations

- [ ] Create `src/ui/investigations_live_tests.rs`, on the harness of
  `proposals_live_tests.rs`, all in one test,
  `a_person_replays_what_an_agent_handed_over`: the app serves a Bookshop
  file; two real `tabletist` processes run a bound `query` and a published
  `run` with one label; the app and its backend are dropped and started
  again on the same state directory and keyring; the pasted reference finds
  the first call and the investigation shows both; Run is clicked through
  egui events; the grid equals the process's JSON; a mask is then added and
  a second Run shows `•••`.
- [ ] Docs: `agents.md` (references, investigations, replay, and the
  sentence on published values and the owner's setting), `command-line.md`,
  `sql-editor.md`, `standalone-command-line.md`, `keyboard-shortcuts.md`,
  with the hand-off example. Root-relative links, no version named.
- [ ] `skills/tabletist/SKILL.md`: when to use a label and a reference, to
  give the person the reference, no customer data in a label, `--compact`.
  `tests/skill.rs` must pass; keep the copied instructions short.
- [ ] `assets/i18n/update.sh`, Russian and Brazilian Portuguese filled in
  and marked for native review, then `update.sh --check`.
- [ ] `npm ci && npm run check` in `docs`.
- [ ] All checks above; `git fetch origin main` and
  `git merge-tree --write-tree HEAD origin/main` to report conflicts without
  merging. Final report: shared files, columns, flags, wire members, order
  of integration.

## Evidence asked for, and where it is

| Evidence | Test |
|---|---|
| Two CLI processes, reopened desktop, bound rerun by UI events | `a_person_replays_what_an_agent_handed_over` |
| Output equivalence | `a_replay_answers_what_the_command_line_is_answered` |
| Current policy | `a_mask_added_since_applies`, `lower_limits_since_apply_and_higher_ones_do_not` |
| Stale revisions | `a_publication_replaced_or_withdrawn_is_refused` |
| Same names, different targets | `investigations_name_their_connection_when_names_are_the_same`, `another_target_under_the_same_name_is_refused` |
| Partial historical logs | `a_log_of_an_older_version_gains_the_columns_and_keeps_its_calls`, `a_call_of_an_older_log_is_not_replayable` |
| Expired references | `retention_takes_the_reference_with_the_call`, `an_expired_call_is_not_found` |
| Unsupported parameters | `cut_values_are_not_replayable`, `a_value_that_cannot_be_sent_is_not_replayed` |
| Lossless precision | `every_value_comes_back_exactly`, `compact_rows_are_the_full_forms_bytes` |
| Revoked access | `access_withdrawn_or_off_blocks_it`, `access_withdrawn_while_it_runs_ends_it` |
| Masks, hidden tables | `a_mask_added_since_applies`, `a_table_hidden_since_is_refused` |
| Cancellation | `a_cancel_stops_it_at_the_database`, `closing_the_tab_cancels` |
| Older peers | `an_app_without_the_feature_is_never_sent_a_tracked_request`, `an_older_command_line_reads_an_answer_with_features`, `an_older_app_reads_writes_and_prunes_a_migrated_log`, `an_app_without_the_feature_is_asked_nothing_for_a_tracked_run` |
| Machine output | `the_default_forms_are_unchanged`, `the_reference_is_where_each_format_has_room`, `compact_is_smaller_on_the_bookshop` |
| UI focus | `focus_starts_on_the_heading`, `the_new_controls_are_reached_by_the_keyboard` |
| Log-write failure, concurrent writers | `a_call_that_is_not_logged_has_no_reference`, `many_writers_each_get_their_own_reference` |
| Untrusted log contents | `a_row_written_by_hand_is_not_replayed`, `an_edited_row_is_not_replayed`, `any_changed_field_breaks_the_seal` |
| No new path to original values | `no_request_reads_a_reference_back`, `nothing_of_a_replay_is_kept`, `ask_is_sent_nothing_of_a_replay`, `an_export_ends_with_reference_and_label_and_has_no_seal`, `a_published_run_shows_no_sql`, `a_copy_takes_none_of_the_values_anywhere`, `published_values_leave_the_tab_once_they_may_not_be_kept` |
