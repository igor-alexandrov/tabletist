# Phase 4.3 plan: the standalone command line on macOS and Windows

The design is
`docs/superpowers/specs/2026-12-25-standalone-cross-platform-design.md`; its
sections are cited as §n. Batches run in order on
`phase4-3-cross-platform-cli` from 635505df, in local linear commits, one
topic each. Each batch ends at a review gate before the next starts. Nothing
is pushed without authorization.

Checks, every batch, from the worktree with
`CARGO_TARGET_DIR=<worktree>/target` and `~/.cargo/bin/cargo`:

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
flock /tmp/tabletist-parallel.oruImNf6/build.lock \
  cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

If the lock's folder has expired, the shared lock under the user's cache
directory is used. The workspace does not cross-compile here (`ring` needs
each system's C toolchain), so the platform files are type-checked for
`aarch64-apple-darwin` and `x86_64-pc-windows-msvc` in a scratch crate under
`target/` that includes them by path. That is reported as "type-checked",
never as tested.

Every report has five lists: assertions executed, tests skipped by the
environment, code only compiled or type-checked, coverage that exists only
in CI, and behaviour not verified.

## Batch 1: the seam, no change in behaviour

Goal: Linux behaves exactly as before; the ACL rules exist and are tested.

1. Move the Linux walk to `standalone/trust/linux.rs`. The common types stay
   in `trust.rs` (§1). `Found::id` becomes `FileId`; `gateway.rs`
   `same_snapshot` and `tabletist-db`'s `opened_file()` follow.
2. `Workload` replaces the bare uid in `profile.rs`, `effective.rs`,
   `audit.rs` and `doctor.rs`.
3. `standalone/trust/acl.rs`: `Entry`, `Role`, the macOS rule, the Windows
   rule, the security descriptor parser and the SID text form (§3, §4, §8).
   Pure and safe, compiled on every system.
4. `profile.rs`: `allowed_sids` with its checks (§7). Linux refuses it.
5. Tests: every row of §4's table with each right alone; inherit-only,
   inherited and deny entries; NULL and empty DACLs; unknown entry types;
   descriptors truncated at every length, with offsets out of range and
   overlapping, and entry sizes of 0 and past the end; SIDs with 0, 15 and
   16 subauthorities; the path syntax of §5. The existing 1570 lines of
   `standalone/tests.rs` and the jail scenarios pass with no edit beyond
   renamed types.

Commits: (a) the move; (b) `FileId` and `Workload`; (c) ACL rules; (d)
`allowed_sids`.

Gate: the Linux transcript is byte for byte the same; the jail ran and did
not skip.

### Batch 1 as built

- The rules are `standalone/acl.rs` and `standalone/sid.rs`, beside `trust`
  rather than under it, since they compile on every system today and the
  walk does not.
- No `FileId`: a pair of `u64` holds either system's identity, and
  `opened_file()` already returns one. No `Workload` enum either: a uid here
  and a `Sid` on Windows, one type on each system. The Linux signatures, and
  so the Linux tests, are unchanged.
- The audit log's file operations moved to `audit/linux.rs` in the same way.
- Linux refuses `allowed_sids` by name, where it was an unknown field. The
  check of the SIDs themselves is written and tested, and waits for batch 3.
- The macOS rule has a role for a system folder that administrators may
  write, and the Windows rule one for each audit object, both from the review
  of batch 0.

## Batch 2: macOS

Goal: every trusted file is checked natively on both processors.

1. Manifests: `rustix` for macOS too; `libc` and `exacl` for macOS, each
   with the comment AGENTS.md asks for. `Cargo.lock` is edited by hand for
   the new entries alone and checked with `--locked`.
2. `standalone/trust/macos.rs`: the walk, volume rules, `F_GETPATH`
   spelling and ACL reading (§2, §3). The native job first records the owner,
   group, mode and ACL of `/Library` and `/Library/Application Support`. A
   workload in the `admin` group is refused.
3. The roots of the matrix; `audit.rs` for macOS (§9); standalone reading of
   the existing macOS `managed.toml` path, absent meaning none. Core's
   `managed_file()` is not touched.
4. `standalone.rs`: the runner serves macOS; help names its paths.
   `elsewhere.rs` narrows to systems that are neither Linux, macOS nor
   Windows once batch 3 lands; until then it covers Windows.
5. Native tests without administrator rights (`Trust::under`): `chmod +a`
   for each refused right, on file, folder and parent; `only_inherit` and
   deny entries accepted; `everyone allow read` on a password file refused;
   links, hard links and a FIFO; case variant; `/private` spelling; a disk
   image attached with `-owners off` refused (`hdiutil`, in a temporary
   folder, detached afterwards).
6. `packaging/ci/standalone-macos.sh`: on a disposable runner only, creates
   the ordinary user, provisions the real root, runs
   `tests/standalone_native.rs` as that user (design, Tests).
7. `ci.yml`: job `standalone (macOS)` on `macos-latest` and
   `macos-15-intel`, with `TABLETIST_STANDALONE_REQUIRED=1`.

Commits: (a) the trust backend; (b) roots, audit and runner; (c) native
tests and the CI job.

Gate: Linux green; macOS type-checked. Uncertainties 1 and 2 stay open until
the CI job has run.

### Batch 2 as built

- The fixed places are in `standalone/place.rs`, one set a system.
- Besides its groups, the walk asks at every folder whether the process may
  write it (`faccessat` with `AT_EACCESS`): the kernel lists sixteen groups
  at most, and this counts them all.
- An audit file's own ACL is not read, since only a path could read it. The
  workload may add an entry to its own log and let someone in; nobody else
  can, and nothing made there starts with one.
- `tests/standalone_native.rs` runs as the runner's user and starts each
  program with `sudo -u` as the ordinary one, not as that user itself: most
  tests change root's files between two commands. It lays the real root out
  anew for each test, and only where the script left its mark.
- The transcript is shared (`tests/standalone/transcript.rs`). A publication's
  token binds its snapshot's path, so tokens are set aside on macOS and
  nothing else is.
- Hard links are refused for the audit log alone, as on Linux.
- The native job runs clippy too: the quality job compiles no macOS code.

## Batch 3: Windows

Goal: as batch 2, for Windows, with the policy required.

1. **First, the library gate.** Record in the batch report a review of
   `win-authorization-sys` 0.1.0's `get_security_info`, the capture it calls
   and the buffer it returns, and of the `winsafe` functions used, by file
   and line. Check the parser of batch 1 against MS-DTYP. If the reviewer
   refuses the crate, stop and report BLOCKED.
2. Manifests: `win-authorization-sys`, `winsafe` (feature `advapi`),
   `winapi-util`, Windows only, commented; `tests/graph.rs` updated.
3. `standalone/trust/windows.rs`: opens, pins, roles, final path, volume,
   token (§4, §5, §7). A `Pins` value lives as long as the connection.
4. `tabletist-db`: `opened_file()` on Windows, from the existing
   `same_file::Handle` (volume serial number, file index).
5. The required policy (§6); audit folders and files (§9). `absolute()` and
   `glob()` in `policy/managed.rs` are tested with Windows paths; a change
   there is made only if a test shows it is needed, and is reported, since
   the desktop shares them.
6. The runner serves Windows; help names its paths; `elsewhere.rs` keeps
   the refusal for other systems.
7. Native tests without elevation: with `icacls` under a temporary folder,
   each refused right for `Users` and `Everyone`, inherited and direct; a
   junction and a link on the way and as the leaf; hard link; `subst`; 8.3
   name where the volume makes them; alternate stream; a rename of each
   pinned folder refused while it is held; a second writer on a pinned
   snapshot refused; snapshot swapped before the open.
8. `packaging/ci/standalone-windows.ps1`, the counterpart of batch 2's
   script. It also records the default DACLs of the drive's root and
   `ProgramData`, tries a reparse point on a non-empty folder, and tests the
   missing policy, a root created first by the ordinary user, an elevated
   run, CRLF in password files and stdin, exit codes from `cmd` and
   PowerShell, and `tabletist` resolving to `tabletist.com`.
9. `ci.yml`: job `standalone (Windows)` on `windows-latest` and
   `windows-11-arm`.

Commits: (a) the trust backend; (b) `opened_file()`; (c) policy, audit and
runner; (d) native tests and the CI job.

Gate: Linux green; Windows type-checked; the library review accepted.
Uncertainties 3 to 8 stay open until the CI job has run.

## Batch 4: packaging

Goal: separately installable programs that replace nothing.

1. `archive.sh`: macOS `.tar.gz` and Windows `.zip`, same contents.
2. `check.sh`: `otool -L` allowing `/usr/lib/` and `/System/Library/`
   without AppKit or Security UI frameworks; `dumpbin /dependents` allowing
   a written list of system DLLs, and no `MSVCP*`, `VCRUNTIME*`, `opengl32`
   or `dwmapi`. The lists are written from the first native build and
   reviewed, not guessed.
3. `release.yml`: the `cli` job gains the macOS and Windows targets. macOS
   programs are built without secrets and signed and notarized in a job that
   never runs cargo, as the app is. `sign` and `publish` pick up the new
   names. No secret is added or renamed.
4. `packaging/homebrew/tabletist-cli-formula.rb.in` and
   `packaging/winget/` templates for the CLI, with render checks. No job
   submits them.
5. `packaging.yml`: the CLI job for each system, with its paths listed under
   both `pull_request` and `push`.
6. Tests: `update_release.rs` (the updater never picks a CLI archive),
   `licences.rs`, and a check that no CLI package installs a file named
   `tabletist`, `tabletist.exe` or `tabletist.com`.

Commits: (a) archive and checks; (b) release; (c) Homebrew and winget; (d)
packaging CI.

Gate: Linux archive unchanged byte for byte for the same inputs; workflow
files pass `actionlint` if it is installed, and the report says if not.

## Batch 5: documentation, skill and the final check

1. `standalone-command-line.md`: provisioning for each system with synthetic
   Bookshop data; install, upgrade and uninstall; audit handling; trust
   limits (§3, §4, §5). The Windows recipe creates each folder with its
   final DACL in one call and refuses to repair an existing one.
2. `administrator-policy.md`: the Windows standalone file, and that the
   Windows desktop enforces no policy. `download.md`, `command-line.md`,
   `connections.md`, `files-and-command-line.md`, `what-is-tabletist.md`,
   README and `README-CLI.md`: "Linux only" removed only where it is no
   longer true.
3. `skills/tabletist/SKILL.md`: the places an agent must not read, on each
   system, and `tests/skill.rs`.
4. Desktop strings, if any changed: `assets/i18n/update.sh`, then
   `--check`. In `docs`: `npm ci && npm run check`.
5. Every check above; a fresh comparison with `origin/main` for conflicts,
   without merging sibling branches; the final report.

Gate: the reviewer reproduces doctor, connections, a bound query and a
pinned published run through both programs on Linux, and reads the CI
results for the rest, or the report says that they do not exist yet.

## Shared files, for the other pairs

| File | Change here | Risk |
|---|---|---|
| `crates/tabletist-runtime/Cargo.toml`, `Cargo.lock` | platform libraries | conflicts are additive |
| `runtime/src/standalone/{profile,effective,audit,doctor,gateway}.rs` | identity and platform roots | 5.1 may add an engine to profiles; 4.5 may read audit records |
| `crates/tabletist-db/src/lib.rs` | `opened_file()` on Windows | small |
| `crates/tabletist-cli/src/standalone.rs`, `help.rs` | platform gate and paths | 4.5 may change output |
| `.github/workflows/{ci,release,packaging}.yml` | jobs added | additive |
| `docs/src/content/docs/*`, `SKILL.md` | platform sections | text conflicts |

No wire change (revision 4), no audit schema change, no new flag. Profile
schema: one optional key, `allowed_sids`. No order is needed
between the branches; whichever merges second rebases the profile files.

## Decisions

Accepted in review on 2026-12-25: the required Windows policy (§6),
`allowed_sids` (§7), and refusing macOS aliases (§2). `exacl` by path (§3)
is accepted on conditions: administrators' write access to system folders is
handled by name, and no ACL is read by path where the workload may write.
The Windows library (§8) waits for the source review of batch 3, step 1.

Open: **when may the branch be pushed for CI?** Batches 2 and 3 have no native
evidence before that. The best point is a draft pull request at the end
of batch 2, since what macOS shows about the test harness helps batch 3.
