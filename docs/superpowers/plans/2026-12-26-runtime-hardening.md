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
  `postgres`, `mysql`, `mariadb`, `proposals`, `ssh` and `ssh-agent`
  suites, on a developer's computer or in CI. Each runs against isolated,
  disposable database and SSH fixtures, never a server in use.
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

Starts only when both #506 and #510 are merged, from a `main` that has both.
Until then none of it is begun. Read what was merged first. What follows are the questions to answer. The answers and names come
from the merged code and its designs, not from here.

### Standalone on each system (#506)

Standalone runs on Linux, macOS and Windows. `standalone/place.rs` in
`crates/tabletist-runtime/src` has its places,
`docs/src/content/docs/standalone-command-line.md` is what an administrator
follows, and `docs/superpowers/specs/2026-12-25-standalone-cross-platform-design.md`
has the reasons. §4 says where the systems differ.

- [ ] The native jobs pass on the commit under review: `standalone-macos` on Apple
  silicon and Intel, `standalone-windows` on x64 and ARM64.
- [ ] Redis and app-only refusals are the same on each system. The native
  suites cover `mcp` and `proposal` (§6). Add batch 3's other commands, and
  that the audit log stays as it was, to the native fixtures in `native.rs`
  and `native_windows.rs`.
- [ ] The policy that Windows requires is held by
  `the_administrators_policy_must_be_there_and_is_kept`, and what it does not
  govern, the Windows app, is said on the website.
- [ ] A profile with the other system's users is refused. `allowed_sids` on
  Linux and macOS, `allowed_uids` on Windows.

### The background service (#510)

**Shutdown authority.** Who may stop the service, and what a stop ends.

- [ ] The owner gives up ownership last. By then no session, call or write
  is running, and nothing it started can still change shared state.
- [ ] This holds for a policy `Reader` job that outran its time limit too.
  Such a job can record a lowering. Hold one back in a test, stop the
  service, start the next one, then let the job go. It must write nothing
  over the new owner's record, or the stop must have waited for it.
- [ ] A stop that runs out of time says what it left, and what is not known.

**An approval that is interrupted.**

- [ ] Cut the desktop off before, during and after it sends an approval, and
  stop the service before and during `COMMIT`. Each time the proposal is
  written once or not at all, and what is said is true. A lost
  acknowledgement is `uncertain`, never a failure.
- [ ] Stop the service while `propose` waits for its answer. The command
  warns as it does for any lost answer.

**Restart and stale endpoints.**

- [ ] Kill the service and start it again over the files left behind. One
  owner results, and a command never reaches the old one or takes a file
  left behind for a running service.
- [ ] After a restart no earlier proposal waits. `proposal` says
  `unknown_proposal`, and nothing says that it was not saved.

**Revocation.**

- [ ] Lower a grant, change the administrator's policy and lock the keyring,
  each during a read, a waiting proposal and a write. The call ends, the
  proposal is revoked, and a write before its last check rolls back.
- [ ] A restart gives back nothing that was taken away.

**Clients at the same time.**

- [ ] Several commands, an MCP session and two desktops at once. Each call
  has one log entry, two approvals of one proposal write once, and a desktop
  that does not read holds nobody up.
- [ ] Two starts at once leave one owner.

**Standalone stays apart.**

- [ ] With the service running, stopped and paused, `tabletist-cli` and
  `tabletist --standalone` answer the same from their profile. They open no
  endpoint of the service, start nothing and read none of its files.
- [ ] Commands that manage the service are `not_in_standalone`, before a
  profile is read.
- [ ] With the service gone, a desktop command says so and never turns to
  standalone.

**Negotiation and a whole workflow.**

- [ ] An app at revision 4 with `tracked_calls`: tracked SQL is served, and
  keys are `app_too_old` with nothing sent.
- [ ] One scripted agent on a disposable database: `doctor`, schema, a
  published run, a tracked query, `propose`, a lost answer, `proposal`.

### Native runs

- [ ] Run the merged tests on each system and processor that a release is
  built for, on that processor. A cross-compiled build proves only that it
  compiles. For standalone, `ci.yml` runs ARM64 natively on macOS and
  Windows, and `packaging.yml` installs and runs the archive on Linux ARM64
  where packaging paths changed.
- [ ] Name every system and processor that was not run. A skipped test is
  not a run.

## Acceptance

- Every invariant in §5 has a test that ran, or is named as not covered.
- Every check above has run on the commits it is claimed for.
- §4 matches the merged code, and the skill, the copied instructions and
  the website say what the program says.
