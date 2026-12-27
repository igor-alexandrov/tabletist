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

1. Manifests: `rustix` for macOS too; `libc` and `exacl` for macOS (now
   `calcifer-macos-acl`, see "Review of the pull request"), each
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
- An audit file's own ACL is not read (design §3). The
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
2. Manifests: `win-authorization-sys`, `win-security-identifier`,
   `check_elevation`, `winsafe` (feature `kernel` alone), `winapi-util`,
   Windows only, commented; `tests/graph.rs` updated.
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

### Batch 3's library review

Read on 2026-12-25 from the packages the lock names (their checksums are the
lock's). Paths are inside each package.

**`win-authorization-sys` 0.1.0: taken.** One function is used.

- `src/security/query.rs:152`, `get_security_info`, borrows the handle and
  refuses, before any call, a kind of object it does not know to be safe with
  any handle. We pass `FILE`.
- `query.rs:181` asks `GetSecurityInfo` for the descriptor alone, with null
  for the four pointers into it. The memory Windows returns is owned at once
  by `LocalAllocation` (`src/security/sddl.rs:107`), freed exactly once on
  every path. The status, then a null descriptor, are refused.
- `src/security.rs:298`, `capture`, has Windows check the descriptor, rebuilds
  it with `MakeAbsoluteSD` and `MakeSelfRelativeSD` in buffers of the size
  Windows asked for, and has it checked again. It does not trust
  `GetSecurityDescriptorLength`, and says why.
- `security.rs:498`, `as_bytes`, lends the owned copy.
- New with it: `io-buffers` 0.1.0 (its aligned buffer is freed with the
  layout it was made with), `win-error-codes` 0.0.2 (no `unsafe`) and
  `wtf-string` 0.1.0 (for SDDL text, which we do not use). None has a build
  script. `windows-sys` and `windows-core` were in the lock.
- What stays: it is new, with one author and few users. An update needs this
  review again.

**`win-security-identifier` 0.2.0: taken** for the user of the process's
token. Two functions are used.

- `src/ext/windows/get_current_sid.rs:129`, `get_current_user_sid`, opens the
  process's own token for `TOKEN_QUERY` and owns the handle at once. It asks
  Windows for the size and refuses one that does not fit (178).
- The answer is written into a `MaybeUninit<SE_TOKEN_USER>` on the stack
  (184), Windows' own type for the largest answer. Its size and alignment are
  what a `TOKEN_USER` and the largest SID need by assertions the compiler
  checks (29, 33). Nothing is cast from bytes, and no allocation is made or
  freed.
- The SID is copied into a `StackSid` (`src/stack_sid.rs:445`) while that
  buffer lives, by the count of subauthorities in it. A count outside 1 to 15
  stops at `src/sid.rs`, `min_layout`. `as_bytes` lends the copy, which our
  own `Sid::read` then reads by the rules it has for a file's entries.
- `build.rs` asks the compiler for one unstable feature and does nothing
  else. New with it: `win-security-identifier-parsing` 0.2.0 (no `unsafe`)
  and `widestring` 1.2.1 (for account names, which we do not ask for; its
  source was not reviewed). It is from June 2026 and has one author.

**`check_elevation` 0.3.0: taken** for whether the process is elevated.
`src/lib.rs:22` is the whole crate: it opens the same token, reads a
`TOKEN_ELEVATION` into one on the stack of its own type and size, and closes
the handle on every path. It uses `windows-sys` 0.52, in the lock already.

**`nt-token` 0.5.0, that version alone: taken later (batch 13)** for the
elevation type, which tells an administrator's filtered token from a standard
user's. Two functions are used, both in `src/lib.rs`.

- `OwnedToken::from_current_process` opens the process's own token and owns
  the handle; `Drop` closes it once.
- `Token::elevation_type` (287) reads a `TOKEN_ELEVATION_TYPE` into one on the
  stack, of its own type and size, and passes on a failure.
- Its functions that return SIDs, `groups()` and `user()` among them, stay
  refused: they cast a `Vec<u8>` to structures of a stricter alignment. So
  the token's groups are not read, though deny-only Administrators among them
  would say the same more directly. No crate was found that reads them
  soundly.
- It has no build script. It brings `windows` 0.61 beside the 0.62 of the
  desktop, nine crates in all, of which `windows` is named by us for
  `TOKEN_QUERY`.
- **What it does not see:** a process someone has deliberately stripped of its
  rights (`runas /trustlevel`) where the account has one token alone: the
  built-in Administrator, or any administrator with UAC turned off. Its type
  is `Default` and it is not elevated.

**`winsafe` 0.0.29: taken without its `advapi` feature**, for the drive and
the volume alone. `src/kernel/funcs.rs`: `GetDriveType` (353),
`GetSystemDirectory` (782) and `GetVolumeInformation` (1003) give Windows
buffers of `WString`, which are zeroed `Vec<u16>` or arrays, with their true
lengths, and `String::from_utf16` reads them.

Read for the token and not taken:

- `winsafe`'s own `GetTokenInformation`
  (`src/advapi/handles/haccesstoken.rs:146`). It allocates bytes and makes a
  `Box` of the structure from them with `Box::from_raw`, whose contract is
  memory allocated with the structure's own layout. That is broken where the
  box is made, so leaking it, as this batch first did, repairs nothing. The
  function is not compiled in now.
- `nt-token` 0.5.0: `user()` (`src/lib.rs:395`) makes a `&TOKEN_USER` of a
  `Vec<u8>` whose alignment nothing establishes. A second version of
  `windows` was not the obstacle.
- `windows-token` 0.2.1: does not say whether a token is elevated.
- `sysinfo` 0.40.5: gives a process's user, soundly as far as was read, but
  not its elevation, and is a great deal more than the question.
- `clack-private-fs` 1.0.0: reads the user soundly and does not give it out.
- `stellar-agent-windows-identity`: reads the user soundly; it is a wallet's
  internal crate, with no stable version.

**`winapi-util` 0.1.11** (`src/file.rs:20`, `information`) was in the tree.

The parser of batch 1 was compared with the layouts of MS-DTYP 2.4.6 (the
descriptor), 2.4.5 (the list), 2.4.4.1 and 2.4.4.2 (entries) and 2.4.2.2 (the
SID) from memory, without opening the document again: offsets, sizes
and byte order agree. The native job reads what Windows itself wrote.

### Batch 3 as built

- `place.rs` gives its paths by function, since Windows' drive is asked of
  Windows. Where it does not say, the root is on a drive no path can name,
  and everything is refused.
- `standalone/user.rs` is who runs the process: a uid, or a SID and whether
  the token is an administrator's.
- A trusted file with a second name is refused on Windows (`HardLink`), as
  the design says; elsewhere that stays the audit log's rule alone.
- The last folder of every path is held whole, not only a snapshot's: a CA or
  password file outside the root has the stricter rule.
- A snapshot's pins are in its session, dropped after its connection. Other
  files are read from the handle that was judged, so theirs end with the read.
- Files other than snapshots are opened letting others write, so that an
  administrator's editor does not stop a command.
- The audit log's files are made with the rights the folder gives, and judged
  after they are made: one in a folder laid out without them is refused.
- `absolute()` and `glob()` needed no change for Windows paths; tests say so.
- The native tests run as an administrator and hand each command to a copy
  of themselves that runs as the ordinary user (`agent`), so that arguments
  and output pass through no shell.
- **Not tested natively:** Ctrl+C on Windows (a console event for the
  program alone takes a call the tests have no safe way to make); a NULL DACL
  and an entry of an unknown type (`icacls` makes neither: the rules' own
  tests cover them); a ReFS or network volume.
- `aarch64-pc-windows-msvc` is compiled only by the native job.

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

### Batch 4 as built

- `archive.sh` packs the six targets. Linux's command is untouched (same
  bytes as before for the same input). macOS' tar has no `--sort` or
  `--mtime`, so names are given in order and times set on the files. The
  Windows zip is written by Python 3, which every runner has.
- `check.sh` picks its list by the system it runs on. Item 2 said the lists
  come from the first native build. There has been none, so they come from
  evidence instead: macOS' from the frameworks the resolved crates link,
  Windows' from what the released app (0.11.1) imports, less a window's
  libraries. The first native run confirms them or fails and names the
  library. A new one is then reviewed, not added to get past the check.
- macOS programs are built on a runner of each processor, not
  cross-compiled, so the check can run them; Windows' too. `macos` signs and
  notarizes both in one submission. `notarytool --wait` can end with 0 on a
  refusal and nothing can be stapled to a bare program, so `sign-macos.sh`
  reads the status and then asks `codesign` for the ticket. That job's
  timeout went from 150 to 240 minutes for the second wait on Apple's queue.
- The unsigned programs are artifacts named `macos-unsigned-*`, which `sign`
  and `publish` leave out; a test in `update_release.rs` reads both patterns.
- The winget templates are in `packaging/winget/cli/`: `render.sh` fills
  every template beside it, and the app's manifests must stay three.
- The smoke tests for macOS and Windows make a user and provision the real
  root, so they run only on a disposable CI runner.
- `.gitattributes` keeps `packaging/cli/` at LF: Git's bash runs the scripts
  on Windows.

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

### Batch 5 as built

- The guide has one table of places, then a recipe for each system. The
  example profile stays Linux's, since a test runs it as written.
- The Windows recipe is run as written by `smoke-windows.ps1`, and its
  helper `New-Held` by `native_windows.rs` too: a name that is taken (a
  folder, a file, a junction, a folder an ordinary user made first in
  `ProgramData`) is refused and unchanged. It calls `CreateDirectoryW`
  through PowerShell's `Add-Type`, since .NET's own call accepts a folder
  that is there. The layout is one block: pasted line by line, a console
  would go on after a refused folder.
- The macOS recipe has not been run as written. Its owners and modes are
  those the native and smoke tests lay out. All of this waits for CI.
- `connections.md`, `what-is-tabletist.md` and the README said nothing of
  standalone mode's systems, so they are unchanged.
- No desktop string changed, so the translations did not either.

## Review of the pull request

What the review of #506 found, each checked against the code first:

- `exacl` looked up whom each ACL entry names, so `doctor` could ask a
  directory server. `calcifer-macos-acl` 0.1.0 took its place: the list is
  read from the open descriptor and no name is looked up (design §3, §8).
  `tests/graph.rs` keeps `exacl` out.
- The workload's audit folder on Windows must have a protected DACL.
- `euid` is compiled for Linux and macOS alone, as `rustix` is. Checked by
  compiling the runtime for FreeBSD, which failed before.
- The `macos` job of `release.yml` ran the packed program with the signing
  keychain open. `cli-macos-check` runs both programs now, with no secret,
  and `sign` waits for it. The unsigned programs are kept 15 days, so that
  the signing can be tried again without a build.
- The install blocks of the guide and of README-CLI went on after a wrong
  checksum. `tests/skill.rs` runs them with one.
- `render.sh` escapes its base URL, and `packaging/winget/nested.py` looks
  for the exact file an installer names.
- `smoke-macos.sh` asks as a second ordinary user: the runner's own is an
  administrator, refused earlier and for another reason.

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
The review of the pull request replaced `exacl`: no ACL is read by path now.
The Windows library (§8) waits for the source review of batch 3, step 1.

Open: **when may the branch be pushed for CI?** Batches 2 and 3 have no native
evidence before that. The best point is a draft pull request at the end
of batch 2, since what macOS shows about the test harness helps batch 3.
