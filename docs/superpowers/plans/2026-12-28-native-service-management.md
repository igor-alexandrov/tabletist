# Start at login and guarded restart: plan

**Goal:** the system can start the background service at login where the
person asked for it, Tabletist says truthfully whether it will, and a restart
never ends a program's work.

**Design:** `docs/superpowers/specs/2026-12-28-native-service-management-design.md`,
cited as §n.

**Rules.**

- All work is in the worktree `.claude/worktrees/phase4-7-native-service-management`,
  on the branch `phase4-7-native-service-management`. No other checkout is
  touched.
- One batch at a time, reviewed before its commit.
- Whoever builds a batch pushes nothing. After batch 5 Codex, and nobody
  else, pushes the branch as a draft pull request, for native CI.
- A behaviour change starts with a test that fails for the stated reason.
- No test or hand check touches a developer's login configuration, keychain
  or running service. Real registration runs on disposable CI runners alone.
- A batch says what was run, what was only compiled and what was skipped.
- A dependency or feature is added in the batch that uses it, with its reason
  in `Cargo.toml`.

## Batches

| Batch | Builds | Depends on |
|---|---|---|
| 1. Review and design | The architecture review, the design and this plan | |
| 2. Shared model | State, the command table, ownership, path rules, the provider's two operations | 1 |
| 3. Linux | systemd user unit and its link | 2 |
| 3b. Readiness | The core of §12: a check that serves and writes nothing, and a read that may ask the person. Commands say it in 6, the window in 7 | #529 |
| 4. macOS | LaunchAgent and what blocks it | 2 |
| 5. Windows | Task Scheduler task | 2 |
| 6. Command line and service | `service install`, `enable`, `disable`, `uninstall` and `restart`, `startup` in `service status` and `doctor`, `serve --at-login`, `StopIfIdle` | 3, 3b, 4, 5, and the draft's native CI |
| 7. Desktop | Backend commands, roles, Settings › Agents, catalogs | 6 |
| 8. Recovery, packaging, native CI | Interrupted changes, the Windows uninstaller, real registration on runners | 6, 7 |
| 9. Documentation and validation | Website, skill, the whole suite, hand tests listed | all |

### 2. Shared model

Files: `crates/tabletist-core/src/startup.rs`, `startup/state.rs`,
`startup/program.rs`, their tests.

- [ ] Definition, registration and program as separate enums, and `next_login`
      with its reasons (§3). Unread is `unknown`.
- [ ] The command table as one pure function from state and command to steps.
- [ ] Path rules, with the system's facts given as values, each row tested.
- [ ] Inspect and apply, with folders and the system programs' runner as
      arguments. The lock, the compare with what was shown, the second look.
- [ ] A test provider that fails after any chosen step.

Done when each row of §3's tables is a test and no native code exists.

### 3. Linux

Files: `startup/linux.rs`, `startup/unit.rs` (pure).

- [ ] The unit's text and escaping, and reading it back.
- [ ] The one wants link. Other links to the unit survive `disable`.
- [ ] `systemctl --user show` read by property: mask, drop-in, another file in
      front, no manager. `is-enabled` read strictly.
- [ ] Folder variables compared with the manager's.
- [ ] `packaging/ci/startup-linux.sh`, run on a disposable runner alone. Its
      job comes with those of the other systems, at the end of batch 5.

Checked here with a stand-in for `systemctl` and folders of the test's own.
If `systemd-analyze` is there, `systemd-analyze --user verify` reads the
unit from a temporary folder.

### 3b. Readiness, the core

Files: `secrets.rs`, `secrets/quiet.rs`, `approvals/store.rs`,
`service/policy.rs`, `service/readiness.rs`, `service/commands.rs`,
`tabletist-cli`'s `commands.rs`, `tests/service/`.

- [ ] `SecretError::InteractionNotAllowed` for -25308 alone and for a locked
      item on Linux.
- [ ] `store::peek`, given nothing that can write.
- [ ] The policy worked out from values, shared by a look and the check. The
      look behaves as before.
- [ ] `readiness::check`: `serve --check` from this program's own file on
      macOS, and this process elsewhere. It says which.
- [ ] `readiness::authorize`: one read that may ask, its text dropped where it
      was read, then the check.
- [ ] Process tests over the fixture's keyring: each verdict, the three
      answers of a person, no prompt but the asked one, and a folder that is
      the same afterwards.

Nothing calls the two yet but the tests and `serve --check`.

### 4. macOS

Files: `startup/macos.rs`, `startup/plist.rs` (pure), `tabletist-appkit` for
the approval's status.

- [ ] The plist's text and escaping, and reading it back.
- [ ] Staged, turned on by writing it in place, turned off with no `bootout`.
- [ ] `print-disabled` parsed, and not known where it does not parse.
- [ ] `statusForLegacyURL` behind a safe call, not known before macOS 13,
      where the class is not there and nothing of it is linked. It goes again
      if native CI shows that it does not tell.
- [ ] `packaging/ci/startup-macos.sh`, run on a disposable runner alone. Its
      login is `launchctl bootstrap`, run by the script: a runner cannot log
      out. What a real login does stays a hand test.

Pure parts are tested on Linux. The rest is type-checked here and run in CI.

### 5. Windows

Files: `startup/windows.rs`, `startup/task.rs` (pure), `winsafe`'s `taskschd`.

- [ ] The task's XML, and a comparison by meaning with what Windows returns.
- [ ] Registered turned off, without overwriting a task that came since.
- [ ] Turned on and off, and removed, through `winsafe` alone. Absent told
      from unreadable. The whole task checked before each change.
- [ ] The user's SID in the name. Nothing where the program is elevated.
- [ ] `packaging/ci/startup-windows.ps1`, run on a disposable runner alone.

Pure parts are tested on Linux. The rest is type-checked here and run in CI.

### Native CI on the draft, after batch 5

- [ ] Batch 5 ends with one job for each system that runs its provider alone,
      as an ordinary user on a disposable runner: prepare, turn on, turn off,
      remove, with the state read after each. The scripts refuse any other
      machine.
- [ ] Codex pushes the draft. What the jobs show settles these *to prove*
      points before batch 6: registering a Windows task as an ordinary user,
      and what `statusForLegacyURL` tells.
- [ ] A provider that a system refuses goes back to the design.

### 6. Command line and service

Files: `tabletist-cli` (`commands.rs`, `help.rs`, `front.rs`,
`standalone.rs`), `service/run.rs`, `service/commands.rs`,
`service/launch.rs`, `cli/doctor.rs`, `control.rs`, `src/entrypoint.rs`.

- [ ] `serve --at-login`: paused only for a silent keyring or a look that took
      too long. Every other first refusal ends it (§5).
- [ ] While paused at login the endpoint for programs is not bound. `doctor`
      and `service status` say why.
- [ ] `StopIfIdle` in one turn. `PROTOCOL` stays 1, and a service without it is
      `app_too_old` and left running.
- [ ] A race test: calls and proposals sent while the question is asked. Each
      is either finished by a service that refused to stop, or refused before
      a database is reached.
- [ ] `service restart` with each outcome of §6, a failed start among them.
- [ ] Lingering in the reasons `service status` gives.
- [ ] `readiness` in `doctor`, beside what a running service says and told
      apart from it (§12). The older keys, `status` and exit codes stay. No
      folder, log or lock is made. The control protocol is as it was.
- [ ] `enable` says what the check of 3b found, and never runs the entry's
      path. It stays on whatever that was.
- [ ] The words of `Unapproved::Silent`, which name the button and claim no
      cause.
- [ ] `--at-login` waits paused for each of the three keyring details of §12.
- [ ] `service install`, `enable`, `disable` and `uninstall`, their JSON and
      codes. No `startup` command. Standalone and the demo refuse them.
- [ ] `startup` in the JSON and the table of `service status` and `doctor`
      (§7). `schema_version` stays 1. A test holds the older keys, in each
      runtime state, beside an inspection that works, fails, hangs and does
      not parse: the same values and the same exit code.
- [ ] The Windows installer's test, taken from `tabletist.iss` as it is
      written there, over those same answers: `stopped` and `embedded` let it
      go on, and `background`, `inaccessible` and `incompatible` do not,
      whatever `startup` says. No key `state` anywhere in `startup`.
- [ ] Whatever `tests/skill.rs` checks against the commands, in this commit.

### 7. Desktop

Files: `backend/agents/beside.rs`, `src/app/beside.rs`, `model.rs`,
`keymap.rs`, `src/ui/settings/background.rs` and its neighbours,
`assets/i18n`.

- [ ] Roles numbered: a test where the old link ends after the new service is
      found.
- [ ] A window whose service is gone finds one that comes back.
- [ ] `Restart` as one backend command. Attached becomes not attached, with
      **Open attached window**. A failure stays `Gone`.
- [ ] The check before the server is stopped, numbered. The proposals looked
      at again after it. #529's tests pass as they are, but where one needs
      the check's answer first.
- [ ] The check asked for by the person too, with the service stopped, gone or
      paused.
- [ ] **Authorize Keychain access…** on macOS and **Unlock keyring…** on
      Linux, for `keyring_interaction_not_allowed` alone, `Own::Waiting`
      included. No other path of a start asks.
- [ ] What drops a verdict, and one notice for one refusal.
- [ ] Login start read and changed off the UI thread, with the state shown sent
      along. Nothing drawn as on before it was read as on.
- [ ] Keys through the keymap, `assets/i18n/update.sh`, both catalogs.

### 8. Recovery, packaging and native CI

Files: `packaging/windows/tabletist.iss`, `packaging/service-check.sh`,
`packaging/ci/`, `.github/workflows/`.

- [ ] A process ended between any two steps leaves a state that the next
      `enable` or `uninstall` puts right.
- [ ] A program moved, replaced or deleted is reported, and `enable` repairs
      the path.
- [ ] `packaging.yml`'s stand-ins answer with `startup` too, on and off, for
      each runtime state. Setup and the uninstaller do as they do without it.
- [ ] The uninstaller removes the task of its own install alone, after the
      check that no service runs. Setup stops nothing (§10).
- [ ] The jobs of batch 5 through the commands: login start turned on and off
      and removed, with a running service the same instance throughout.
- [ ] Linux on a runner: the unit started by its manager, then stopped with a
      window open, which stays.
- [ ] Each *to prove* of the design settled, and the design corrected.

### 9. Documentation and validation

- [ ] Readiness: `command-line.md`'s two lists of reasons, its
      `approvals_unverified` rows and `doctor`. It says today to close and
      open Tabletist. `SKILL.md`: an agent reads `readiness`, and the button is
      the person's.
- [ ] `command-line.md`, `settings-window.md`, `files-and-command-line.md`,
      `download.md` and `agents.md`: the commands, the files, the limits of
      §9, updates and removal. `command-line.md` says today that nothing
      starts the service at a login: corrected.
- [ ] The background service design's out-of-scope line points here.
- [ ] `skills/tabletist/SKILL.md`: `service install`, `enable`, `disable`,
      `uninstall` and `restart` are the person's to run. `service status` and
      `doctor` are an agent's to read, `startup` included.
- [ ] The checks below, and CI's jobs on the final commit.
- [ ] Hand tests listed with who ran them, and where.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo test --locked -p tabletist-core --features service-fixture --test service
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
assets/i18n/update.sh --check
(cd docs && npm ci && npm run check)
```

## Hand tests

On disposable accounts, never a developer's own login. They need a real login
or a person's answer, so CI does not cover them:

- log out and in with the keyring locked, then unlock it: paused, then
  serving, on each system;
- macOS: deny and allow the item in Login Items, and compare with
  `service status`;
- Linux: a login where `default.target` comes before the display, then
  `service restart` from the desktop;
- Windows: log in on battery, and log off with a call running;
- macOS, readiness, on an account with a keychain of its own. Each with
  `doctor`'s answer and `codesign -d -r-` of the program written down:
  - signed with a Developer ID: approve, start the service, update to another
    signed build, start again;
  - built here and signed ad hoc: approve, start, build again with a change,
    start again. The window must serve on. What the check says is written down;
  - from there: **Allow**, then **Always Allow**, then **Deny**, then the
    question closed with Escape;
  - the program replaced on disk while the old window runs;
  - the keychain locked, with a program it knows;
  - a login with login start on, after each of the two builds;
- Linux: the same button with a locked collection, and with no Secret Service;
- a native reader's look at the Russian and Brazilian Portuguese text.

## Risks

| Risk | What is done |
|---|---|
| The Mac's failure is not the one assumed | The codes are told apart first, and `doctor` on that Mac says which it is. No text claims a cause |
| The check says yes and the service is refused | The service looks for itself, and #529's return stands |
| Windows does not let an ordinary user register the task | The draft's native CI after batch 5 shows it before batch 6 builds on it. If refused, stop and return to the design |
| macOS does not tell whether the item is allowed | `unknown`, with where to look. Never `starts` |
| A call slips past the restart's check | The race test of batch 6, and one turn for the check and the stop |
| The new part of `service status` misleads an installer already released | No key `state` in it, and the installer's own test over every answer (batch 6) |
| Silent Windows updates fail more often | Said in the pages (§10). Setup stopping an idle service is a later decision |
