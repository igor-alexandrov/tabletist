# Runtime hardening: plan

**Goal:** the ways programs reach a database agree with each other, and
with what the skill and the website say.

**Design:** `docs/superpowers/specs/2026-12-26-runtime-hardening-design.md`,
cited as §n. Its invariants (§5) are what every batch is held to.

**Rules.** Small batches, each reviewed before its commit. A fault is first
shown by a test that fails for the stated reason. No wire, CI, packaging or
dependency change. A result is claimed only for the commit it ran on, with
every skip named.

## Stage A

| Batch | Holds | Tests |
|---|---|---|
| 1. Tracked SQL beside Redis | A session too old for keys is told nothing of Redis, tracked or not. An investigation holds its SQL and no key read between | `a_tracked_call_tells_an_older_session_nothing_of_redis`, `an_investigation_holds_its_sql_and_none_of_the_keys_read_between` |
| 2. A proposal whose answer was lost | It may be waiting, and the command says so with the same codes. The same change sent twice is two proposals. Reads say what they did | `a_proposal_whose_answer_was_lost_may_be_waiting`, `an_interrupted_proposal_is_not_said_to_be_stopped`, `a_proposal_whose_answer_was_not_written_may_be_waiting`, `the_same_proposal_sent_twice_is_two_to_approve` |
| 3. Standalone's refusals | Redis is refused as a profile's engine, in words that hold for standalone alone. App-only commands are refused with a valid profile too, say nothing back and leave no audit entry | `a_profile_out_of_its_schema_is_refused_whole`, `what_needs_the_app_is_refused_with_a_profile_and_leaves_no_audit` |
| 4. Guidance and this matrix | The skill, the copied instructions, the website and the program agree on a lost answer | `a_proposal_whose_answer_was_lost_is_never_sent_again`, `the_command_line_page_quotes_the_agent_instructions_as_they_are` |

### Checks

Focused, from the repository's root:

```sh
cargo test --locked --workspace --test keys --test redis_access
cargo test --locked --workspace --lib -- a_proposal_whose_answer_was_lost the_same_proposal_sent_twice
cargo test --locked --workspace --test cli -- proposal
cargo test --locked --workspace --lib -- a_profile_out_of_its_schema
cargo test --locked --workspace --test profiles
TABLETIST_STANDALONE_REQUIRED=1 cargo test --locked --workspace --test standalone
cargo test --locked --workspace --test skill
cargo test --locked --workspace --lib -- the_proposals_the_help_the_skill
```

The Redis tests start `redis-server`, or the program that
`TABLETIST_TEST_REDIS_SERVER` names. The standalone suite needs user
namespaces, and Podman for its servers.

The whole workspace, and rustdoc:

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

The scripts CI's `quality` job runs:

```sh
ruby .github/test-cache-policy.rb
ruby .github/test-ci-jobs.rb
ruby .github/test-packaging-triggers.rb
python3 .github/test_duckdb_config.py
assets/i18n/update.sh --check
assets/i18n/update_test.sh
```

The website, which also checks its links and headings:

```sh
cd docs && npm ci && npm run check
```

Additional checks and fixtures:

- **Databases and SSH.** `.github/integration.sh build`, then its
  `postgres`, `mysql`, `mariadb`, `proposals`, `service`, `ssh` and
  `ssh-agent` suites, on a developer's computer or in CI. Each runs against
  isolated, disposable database and SSH fixtures, never a server in use.
  `RUNNER_TEMP` names an empty folder for the script.
  `.github/workflows/ci.yml` has the services and the variables each suite
  reads.
- **macOS and Windows.** CI's `test` job for the workspace.
- **Standalone on macOS and Windows.** CI alone, by the `standalone-macos` and
  `standalone-windows` jobs. They lay out the real root and make users, so
  their scripts refuse any machine but a disposable runner. Do not set
  their variables to get past that on a computer in use.
- **By hand, on a disposable database.** Run `propose` and press Ctrl+C.
  Open the list with **Show the changes programs proposed**, and check what
  is there. The interrupt may have come before Tabletist took the proposal,
  so nothing may be pending, and that is no failure. If one is pending,
  reject it. Either way the rows are unchanged. Do this in both workflows:
  - classic: the **Proposals** view of the Agents tab;
  - Omarchy: `:proposals`, or `p` in the Agents tab.

### After the rebase onto #506

This is still Stage A, and does not open Stage B.

- [ ] Stage A's standalone checks pass again on Linux.

## Stage B

Works from a `main` that has both #506 and #510. Under each question are the
tests that hold it, and what no test does. A named test says where the
question is asked, not that it ran. A box is ticked for a run on the commit
under review, once nothing is missing or what is missing is accepted.

| Batch | Holds | Tests |
|---|---|---|
| 5. Revision 4 with tracked calls | An app of revision 4 that says `tracked_calls` is sent tracked SQL whole, and no key | `an_app_of_revision_four_is_sent_tracked_sql_and_no_key` |
| 6. A proposal's unwritten answer beside the service | The JSON error is last on standard error, with the warning, and the proposal waits once. The note for the person stays where the answer was written | `an_answer_not_written_with_no_window_ends_with_its_error`, `what_was_proposed_with_no_window_is_approved_in_one_and_written_once`, `a_service_with_no_display_says_that_nobody_can_review` |
| 7. App-only refusals on macOS and Windows | With a profile that serves, the native suites refuse what Linux's does, and `service status` too. Nothing given is said back, and the audit log has the profile's own read alone | `neither_mode_falls_back_to_the_other`; on Linux `commands_that_need_the_app_are_refused_before_anything_is_read` has `service status` |
| 8. A proposal and a restart | The next service does not know the id, holds nothing and writes nothing. The grant stays, and one given anew is taken | `a_proposal_that_waited_is_unknown_after_a_restart` |
| 9. A whole workflow | One service, from `doctor` to an approved write. Each step asks with what an earlier one was told, and a call made with no window is replayed in one opened after | `an_agents_work_goes_on_from_its_first_read_to_an_approved_write` |

The service's processes, beside Stage A's checks:

```sh
cargo test --locked -p tabletist-core --features service-fixture --test service
cargo test --locked -p tabletist-core --lib -- service:: ownership:: an_app_of
```

The first is behind a feature, so `cargo test --workspace` alone does not run
it. CI's `test` job does on each of its systems, and its integration job runs
`a_server_is_written_once_by_what_was_approved` against each server. Batches
8 and 9 are for Linux and macOS. Batch 7's native tests run in the
`standalone-macos` and `standalone-windows` jobs alone, and anywhere else are
skipped or not built.

### Standalone on each system (#506)

Standalone runs on Linux, macOS and Windows. `standalone/place.rs` in
`crates/tabletist-runtime/src` has its places,
`docs/src/content/docs/standalone-command-line.md` is what an administrator
follows, and `docs/superpowers/specs/2026-12-25-standalone-cross-platform-design.md`
has the reasons. §4 says where the systems differ.

- [ ] The native jobs pass on the commit under review: `standalone-macos` on Apple
  silicon and Intel, `standalone-windows` on x64 and ARM64.
- [ ] Redis and app-only refusals are the same on each system. Linux has
  `what_needs_the_app_is_refused_with_a_profile_and_leaves_no_audit`. The
  native `neither_mode_falls_back_to_the_other` has the same commands but a
  tracked `run`, with `mcp`, `serve`, `service start` and `service status`
  (batch 7). It is held by a native run on each system.
- [ ] The policy that Windows requires is held by
  `the_administrators_policy_must_be_there_and_is_kept`, and what it does not
  govern, the Windows app, is said on the website.
- [ ] A profile with the other system's users is refused. `allowed_sids` on
  Linux and macOS: `a_profile_out_of_its_schema_is_refused_whole`.
  `allowed_uids` on Windows, as installed:
  `a_malformed_or_missing_configuration_has_its_code`.

### The background service (#510)

**Shutdown authority.** Who may stop the service, and what a stop ends.

- [ ] The owner gives up ownership last, and nothing it started writes the
  approvals after that.
  `a_service_starts_with_no_display_answers_and_stops`,
  `a_stop_ends_a_call_and_is_soon_over`.
- [ ] This holds for a policy `Reader` job that outran its time limit too. The
  stop does not wait for it. The job holds the folder until it is done, so
  the next owner starts after its last write.
  `a_look_that_outlives_the_service_writes_before_the_next_owner`,
  `a_start_that_ends_before_its_look_keeps_the_folder_until_the_look_ends`,
  `a_job_keeps_what_its_handle_holds_until_it_is_done`.
- [ ] A stop that runs out of time says what it left, and what is not known.
  Its words: `a_stop_that_was_not_answered_says_no_counts`,
  `a_stop_with_writes_under_way_sends_the_person_to_the_rows`. Missing: a
  service whose write or session outlasts the ten seconds a stop gives them.

**An approval that is interrupted.**

- [ ] Cut the desktop off before, during and after it sends an approval, and
  stop the service before and during `COMMIT`. Each time the proposal is
  written once or not at all, and what is said is true. A lost
  acknowledgement is `uncertain`, never a failure.
  - The desktop: `a_link_cut_inside_the_frame_approves_nothing_and_after_it_goes_on`,
    `a_window_killed_after_it_approved_leaves_the_write_to_the_service`.
  - The service: `a_service_stopped_before_the_commit_writes_nothing`,
    `a_stop_before_the_commit_ends_the_write_and_during_it_does_not`,
    `an_approval_whose_service_died_is_not_known`.
  - What is said: `a_commit_whose_answer_was_lost_is_uncertain_never_failed`,
    `a_lost_link_leaves_an_approval_unknown_and_the_rest_unanswered`.
  - Missing: a real service stopped or killed during `COMMIT`. The second of
    the service's tests withdraws the policy inside one process instead.
- [ ] Stop the service while `propose` waits for its answer. The command
  warns as it does for any lost answer. Missing with the service.
  `a_proposal_whose_answer_was_lost_may_be_waiting` has an app that goes away.
- [ ] An answer that cannot be written ends with its error (batch 6).

**Restart and stale endpoints.**

- [ ] Kill the service and start it again over the files left behind. One
  owner results, and a command never reaches the old one or takes a file
  left behind for a running service.
  `a_killed_service_leaves_nothing_the_next_one_trips_over`,
  `an_owner_that_says_nothing_is_left_alone`,
  `a_service_of_another_version_is_left_alone`,
  `a_window_that_serves_is_left_alone`.
- [ ] After a restart no earlier proposal waits. `proposal` says
  `unknown_proposal`, whose words say that a proposal is kept while Tabletist
  runs. `a_proposal_that_waited_is_unknown_after_a_restart`.

**Revocation.**

- [ ] Lower a grant, change the administrator's policy and lock the keyring,
  each during a read, a waiting proposal and a write. The call ends, the
  proposal is revoked, and a write before its last check rolls back.
  - A grant: `a_connection_switched_off_outside_ends_its_call_and_stays_off`,
    `what_was_taken_away_since_the_review_cannot_be_approved`,
    `a_revocation_during_the_write_rolls_it_back`.
  - The policy and the keyring, during a read:
    `an_administrators_rule_added_later_holds_at_once`,
    `a_keyring_that_locks_ends_the_call_and_refuses_the_next`.
  - An approval whose check fails, before it and before the write:
    `an_approval_needs_a_check_of_its_own_before_it_and_before_the_write`.
  - Missing with a real service: the policy or the keyring changed while a
    proposal waits, or during a write.
- [ ] A restart gives back nothing that was taken away.
  `one_refused_read_is_enough_for_a_lowering_to_stay`,
  `a_lowering_seen_without_the_keyring_stays`,
  `what_the_keyring_would_not_record_is_denied_all_the_same`.

**Clients at the same time.**

- [ ] Several commands, an MCP session and two desktops at once. Each call
  has one log entry, two approvals of one proposal write once, and a desktop
  that does not read holds nobody up. Each part alone:
  `a_window_closed_and_opened_again_misses_and_repeats_nothing`,
  `three_windows_are_told_the_same_and_one_tells_the_person`,
  `two_windows_that_approve_together_write_once`,
  `a_window_that_does_not_read_holds_nobody_up`. Missing: an MCP session with
  the service, and all of it at once.
- [ ] Two starts at once leave one owner.
  `twenty_starts_at_once_leave_one_service`.

**Standalone stays apart.**

- [ ] With the service running, stopped and paused, `tabletist-cli` and
  `tabletist --standalone` answer the same from their profile. They open no
  endpoint of the service, start nothing and read none of its files.
  `standalone_never_asks_the_app` has listeners at `mcp.sock` on Linux.
  Missing: a real service in each state, `service.sock`, and its files.
- [ ] Commands that manage the service are `not_in_standalone`, before a
  profile is read. `serve`, `service start`, `service status` and
  `service stop`:
  `commands_that_need_the_app_are_refused_before_anything_is_read`.
- [ ] With the service gone, a desktop command says so and never turns to
  standalone. `a_killed_service_leaves_nothing_the_next_one_trips_over`,
  `neither_mode_falls_back_to_the_other`.

**Negotiation and a whole workflow.**

- [ ] An app at revision 4 with `tracked_calls`: tracked SQL is served, and
  keys are `app_too_old` with nothing sent. What the app serves:
  `a_tracked_call_tells_an_older_session_nothing_of_redis`. What the command
  line sends: `an_app_of_revision_four_is_sent_tracked_sql_and_no_key`,
  `an_app_of_revision_four_is_asked_no_key`.
- [ ] One scripted agent on a disposable database: `doctor`, schema, a
  published run, a tracked query, `propose`, `proposal`, and the person's
  replay and approval in a window.
  `an_agents_work_goes_on_from_its_first_read_to_an_approved_write`, on
  SQLite. A lost answer is held apart, by batches 2 and 6.

### Native runs

- [ ] Run the merged tests on each system and processor that a release is
  built for, on that processor. A cross-compiled build proves only that it
  compiles. For standalone, `ci.yml` runs ARM64 natively on macOS and
  Windows, and `packaging.yml` installs and runs the archive on Linux ARM64
  where packaging paths changed. The service's suite has no run on ARM64
  Linux or Windows, or on an Intel Mac.
- [ ] Name every system and processor that was not run. A skipped test is
  not a run.

## Acceptance

- Every invariant in §5 has a test that ran, or is named as not covered.
- Every check above has run on the commits it is claimed for.
- §4 matches the merged code, and the skill, the copied instructions and
  the website say what the program says.
