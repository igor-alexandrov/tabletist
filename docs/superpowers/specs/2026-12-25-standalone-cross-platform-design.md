# Phase 4.3: the standalone command line on macOS and Windows

Phase 4.1 (#503) serves one restricted read per process on Linux, from a
profile only root can write. This phase brings the same commands to native
macOS and Windows, through both programs:

```
tabletist-cli --profile ci doctor --format json
tabletist-cli --profile ci connections
tabletist-cli --profile ci query bookshop 'SELECT title FROM books WHERE id = $1' --params '[7]'
tabletist --standalone --profile ci run bookshop books_by_author --publication pub_... --params-stdin
```

What differs between the systems is one question: which files may a process
that is not an administrator believe? This document answers it for each
system. Everything after that answer (the profile schema, publications, the
effective policy, the gateway, the output) stays one piece of code.

The plan is `docs/superpowers/plans/2026-12-25-standalone-cross-platform.md`.
The phase before is `2026-12-24-standalone-cli-design.md`, cited as 4.1 §n.
Base: 635505df.

Out of scope: SSH, Files, BigQuery, Redis, proposals, writes, new commands,
a service, new wire fields. **The wire revision stays 4** and the audit
schema is unchanged.

**How sure each claim is.** *Documented* cites a primary source (References,
R1 to R16). *Read* means read in this repository or in a library's source.
*Type-checked* means a scratch crate with `unsafe_code = "forbid"` passed
`cargo check` for that target from Linux, which proves that an API exists
and nothing about how the system behaves. *Assumed* is from general
knowledge, and names the native test that must confirm it. Nothing here has
been run on macOS or Windows.

## What exists (read at 635505df)

- Every module of `tabletist-runtime::standalone` is
  `cfg(target_os = "linux")`. Elsewhere every command answers
  `not_supported`, exit 2 (`crates/tabletist-cli/tests/elsewhere.rs`).
- `trust.rs` walks from `/` with `O_PATH | O_NOFOLLOW` descriptors. Each
  folder and file must be uid 0's, with no group or other write bit. macOS
  has no `O_PATH`, and mode bits say nothing about its ACLs.
- The administrator's policy: `managed_file()` in `tabletist-core` is
  `/etc/tabletist/managed.toml` on Linux and
  `/Library/Application Support/Tabletist/managed.toml` on macOS. **On
  Windows it is `None`: the desktop reads and enforces no administrator
  policy there today.**
- `Connection::opened_file()`, which proves SQLite opened the file the walk
  found, is `cfg(unix)`.
- `packaging/cli/archive.sh` refuses any target but Linux.
- The release signs and notarizes the macOS app. It has no Authenticode
  signing for Windows; integrity there is the release's checksums.

## The platform matrix

| | Linux (4.1, unchanged) | macOS | Windows |
|---|---|---|---|
| Targets | x86_64, aarch64 gnu | x86_64, aarch64 | x86_64, aarch64 msvc |
| Root | `/etc/tabletist/standalone` | `/Library/Application Support/Tabletist/Standalone` | `<system drive>:\ProgramData\Tabletist\Standalone` |
| Profiles | `profiles/<name>.toml` | same, under the root | same, under the root |
| Policy | `/etc/tabletist/managed.toml`, may be absent | `/Library/Application Support/Tabletist/managed.toml`, may be absent | `<root>\managed.toml`, **required** (§6) |
| Policy shared with the desktop | yes | yes | no: the desktop reads none |
| Audit | `/var/lib/tabletist/standalone/audit/<profile>/<uid>` | `<root>/audit/<profile>/<uid>` | `<root>\audit\<profile>\<SID>` |
| Trusted writers | uid 0 | uid 0 | SYSTEM, Administrators, TrustedInstaller |
| Workload identity | effective uid, `allowed_uids` | effective uid, `allowed_uids` | token user SID, `allowed_sids` |
| Refused workload | uid 0 | uid 0 | an administrator's token, elevated or filtered |
| Beyond mode bits | none | ACLs, `noowners` volumes, volume kind | owner, DACL, reparse points, share modes |
| Program | `tabletist-cli` | `tabletist-cli` | `tabletist-cli.exe` |
| Archive | `.tar.gz` | `.tar.gz` per target | `.zip` per target |
| Signing | checksums | Developer ID and notarization, then checksums | checksums; no Authenticode |
| Install | archive | archive; Homebrew formula template | zip; winget manifest template |
| Native libraries | libc, libm, libgcc_s, libstdc++ | `/usr/lib`, `/System/Library` only | system DLLs, no VC++ redistributable, no GUI toolkit |
| Native tests | user namespace jail | `macos-latest` (arm64), `macos-15-intel` | `windows-latest` (x64), `windows-11-arm` |

## Decisions

### 1. One seam: the trusted file operations

`trust` splits into what is common and one backend for each system:

```
standalone/trust.rs           Kind, Untrusted, Trusted, Found, bounds, normal(), reference()
standalone/trust/linux.rs     today's walk, moved whole
standalone/trust/macos.rs
standalone/trust/windows.rs   opens, pins, identity
standalone/acl.rs             pure rules over plain data; compiled and tested on every system
standalone/sid.rs             a SID as bytes and text, and which a profile may name
standalone/audit.rs           the log's rules in common; its file operations in audit/<system>.rs
```

`Trust` keeps its methods (`system`, `read`, `look`, `find`,
`absent_beside`, `folder_at`, and `under` for tests). `Found::id` stays a
pair of numbers: device and inode, or volume serial number and file index.
Who is asking is one type on each system, a uid or a SID, so that no code
holds the other system's kind.

The ACL *rules* are ordinary functions over plain values: an owner, a list
of entries, a role. Linux tests can therefore run every rule with every
table entry. Only reading the values needs the native system, so a passing
Linux test proves the rule and never the reading. Test names say which.

Other Unix systems keep `not_supported`.

### 2. A path must be written as the system spells it

Common to macOS and Windows, whose volumes usually ignore case. After an
object is opened, its path as the system reports it must equal the path the
profile wrote, exactly. Otherwise the file is refused, and the message gives
the system's spelling.

This one rule refuses case variants, 8.3 short names (`PROGRA~1`), trailing
dots, `subst` drives, and the macOS aliases `/etc`, `/tmp` and `/var`. It
matters beyond tidiness: the policy's `path` rules compare text
(`Match::matches`, read), so a second spelling of one file could slip past a
rule that hides it.

The macOS aliases are links the system owns. They are refused with "write
/private/etc/..." and never followed. Refusing costs the operator one edit;
following would need a list of links to believe.

### 3. macOS: ownership, ACLs and volumes

**The walk.** From `/`, each folder is opened from its parent's descriptor
with `O_SEARCH | O_NOFOLLOW | O_CLOEXEC`. The leaf is examined with
`statat(AT_SYMLINK_NOFOLLOW)` first, so a FIFO or a device is never opened,
then opened with `O_NOFOLLOW | O_NONBLOCK`, and device and inode are
compared. For each object:

1. uid 0 and no group or other write bit, as on Linux.
2. Its volume enforces ownership. `MNT_IGNORE_OWNERSHIP` means "VFS will
   ignore ownership information on filesystem objects" (R1); on such a
   volume uid 0 proves nothing. Refused, as is any volume that is not
   `MNT_LOCAL`, or not `apfs` or `hfs`.
3. `fcntl(F_GETPATH)` (R2) gives the spelling §2 compares.
4. Its extended ACL.

**The ACL rule.** An ACL grants on top of the mode bits, and deletion "may
be granted by either this permission on an object or the delete_child right
on the containing directory" (R3). An allow entry is refused, whoever it
names, if it is effective and grants any of `write`/`add_file`,
`append`/`add_subdirectory`, `delete`, `delete_child`, `writeattr`,
`writeextattr`, `writesecurity` or `chown`. No name is compared: root needs
no entry, so an entry that lets anyone write is either a mistake or an
attack. `only_inherit` entries are not effective on the object (R3) and are
skipped, since each child's own ACL is read. Deny entries only take away and
are skipped. A password file may carry no allow entry at all. An ACL that
cannot be read is refused.

**It is read from the open descriptor**, so it is the list of the object that
was judged and is used, whatever its path names by then. A file's is read once
the file is open, after its owner, mode and identity, and before a byte of it
is read. Whom an entry names is never looked up: that would ask the directory
service, which may ask a server (§8).

**System folders administrators may write.** A stock macOS may give the
`admin` group write access to `/Library/Application Support` (to be read on
the CI runners). For that one folder, named in the code, the group's write
bit is let by, and only for group 80: others' write bit, any other group and
any writing ACL entry are still refused. Members of `admin` are the
computer's administrators, so this trusts nobody new, but one of them could
rename our folder without `sudo`. So **a workload whose groups include 80 is
refused**, as an administrator's is on Windows. Every folder from `Tabletist`
down is root's alone.

**The audit folder's files.** The workload can change what is in its own
folder. That folder's ACL must have no allow entry at all, inherited ones
included, so nothing made in it starts with one. The files are looked at from
the folder's descriptor: owner, mode 0600, one link. Their own ACLs are not
read: that takes a descriptor of the file, and closing any descriptor of a
file drops the locks SQLite holds on it in the process.

**Limits.** The walk cannot see a mount root places later; root is trusted.
Someone who can disable System Integrity Protection or use `sudo` is an
administrator.

### 4. Windows: who may write

**The place.** The drive letter comes from `GetSystemDirectoryW`, which
returns the system directory's path (R4), and `ProgramData` is added as a
fixed name. `%ProgramData%` and `%SystemDrive%` are never read: the caller
controls its environment, and `FOLDERID_ProgramData` is itself defined in
terms of them (R5). An installation that moved ProgramData is refused with a
message (a stated limit).

**What each object must be.** Opened with `FILE_FLAG_OPEN_REPARSE_POINT |
FILE_FLAG_BACKUP_SEMANTICS`, so a junction or link is opened itself and not
followed (R6). Then, all read from that handle:

1. Not a reparse point of any kind. OneDrive placeholders, junctions,
   symbolic links and mount points are all refused.
2. A folder, or a regular file with one link.
3. Owner SYSTEM (`S-1-5-18`), Administrators (`S-1-5-32-544`) or
   TrustedInstaller. An owner can always change an object's DACL, so an
   untrusted owner fails whatever the DACL says.
4. A DACL that is present and not NULL. "A null DACL grants full access to
   any user that requests it" (R7).
5. No effective allow entry gives anyone else a right that the object's
   role forbids.

| Role | Rights others may not hold |
|---|---|
| The drive's root, `ProgramData`, and any ancestor above a snapshot, up to its own folder | `DELETE`, `FILE_DELETE_CHILD`, `WRITE_DAC`, `WRITE_OWNER`, `GENERIC_WRITE`, `GENERIC_ALL` |
| `Tabletist`, `Standalone` and all below; the folder that holds a snapshot; every file | those, and `FILE_WRITE_DATA`/`ADD_FILE`, `FILE_APPEND_DATA`/`ADD_SUBDIRECTORY`, `FILE_WRITE_EA`, `FILE_WRITE_ATTRIBUTES` |
| A password file | those, and `FILE_READ_DATA`, `GENERIC_READ`, except for a SID in the profile's `allowed_sids` |
| The workload's audit folder, whose DACL must be protected (`SE_DACL_PROTECTED`): one that inherits is refused | everything; the workload itself may list it and make files, and may not hold `DELETE`, `FILE_DELETE_CHILD`, `ADD_SUBDIRECTORY`, `WRITE_DAC` or `WRITE_OWNER` on it |
| A file of its log | everything, except for the workload, which owns it |

**Why the first row is weaker.** By default, ordinary users may create
folders at the root of the system drive and files in `ProgramData` (assumed;
the native tests record the real DACLs). Refusing that would refuse every
Windows computer. Creating a *new* name beside ours harms nothing. What
would harm is removing or renaming a folder on the way, and that takes
`DELETE` on it or `FILE_DELETE_CHILD` on its parent (R8), which stay
refused. `FILE_WRITE_ATTRIBUTES` on `ProgramData` could turn an *empty*
folder into a reparse point; ours is not empty while a pinned child exists
(assumed; a native test tries it).

**A folder made first by someone else.** A user may create
`ProgramData\Tabletist` before the administrator does. Its owner is then
that user, and it is refused. The provisioning recipe creates each folder
with its final protected DACL in one call that fails where the name is taken
(`CreateDirectoryW`; .NET's `CreateDirectory` accepts a folder that is
there), stops there, and never repairs one it finds: a
handle opened before a DACL was tightened keeps the access it was given.

**Inheritance.** Inherited entries are in the child's own DACL, already
mapped to it (R9), so reading each object's DACL covers them. Entries with
`INHERIT_ONLY_ACE` are skipped. A new folder under `ProgramData` inherits
the right of ordinary users to add files (assumed), so a folder made with
plain `mkdir` is refused, with a message that names the recipe.

The table is read from the safe side: the code lists the harmless rights of
each role, and any other bit refuses, known or not.

**Entry types.** Plain allow and deny entries are understood. Every other
type (object, callback, compound, or one yet to be invented) refuses the
file, as does an SID that cannot be parsed. Deny entries are never counted
in a file's favour.

### 5. Windows: the object checked is the object used

SQLite opens a database by path, so a check followed by an open is a race.
On Linux nobody but root can win it, because nobody else can write any
folder on the way. Windows has the same argument from §4, and a second
defence:

- **Pins.** Each ancestor and the leaf stay open until the connection
  closes, in handles that do not share `DELETE`. Without
  `FILE_SHARE_DELETE`, "no process can open the file or device if it
  requests delete access" (R6), which rename and delete need. Pins ask for
  `FILE_LIST_DIRECTORY` or `FILE_READ_DATA` with `READ_CONTROL`: handles
  opened for attributes alone take no part in sharing checks (assumed).
- **Snapshots** are pinned sharing `READ` only, so no one can write one
  while it is served. SQLite's own open asks to read and shares read and
  write (read in `os_win.c`, R10), so the two agree. A snapshot an
  administrator has open for writing is refused as in use.
- **Identity.** After SQLite opens, volume serial number and file index are
  compared with the pin. They "uniquely identify a file on a single
  computer" while it is open, but not on ReFS (R11), so only NTFS is served.
  `opened_file()` gains a Windows form.
- **Sidecars.** 4.1's rule holds: rollback-journal header, and no `-wal`,
  `-shm` or `-journal` beside the file. Others cannot create them, since the
  folder that holds a snapshot admits no writer.

**Device names.** A path must be `X:\...` on a fixed local NTFS volume.
Refused by syntax: UNC, `\\?\`, `\\.\`, a colon after the drive (alternate
streams), `/`, reserved device names, trailing dots and spaces, and paths
over 259 UTF-16 units. A user can define drive letters in their own logon
session (R12), so `Z:\` may mean something different for each process. Drive
letters defined at boot "are protected from redefinition and deletion unless
the user is an administrator" (R12), and §2's comparison with the final path
refuses a `subst` drive.

**Limit.** A process running as the workload can always attack itself, for
instance by debugging it or giving it another object namespace. Linux has
the same limit with user namespaces. What the profile protects is the
administrator's decisions and credentials against changes by the workload,
and one user from another.

### 6. Windows: a required policy, separate from the desktop's

The standalone policy on Windows is `<root>\managed.toml`, in the format the
other systems use. **It must exist.** Without it every command is refused,
and `doctor` names the missing file. A file holding only `version = 1` adds
no ceiling.

Elsewhere an absent policy means the administrator set none, which is safe
because the desktop reads the same file. On Windows the desktop reads none.
An administrator who writes a policy could reasonably believe it covers the
desktop, and one who wrote none may not know the file exists. Requiring it
makes the choice deliberate. The file sits inside `Standalone`, so its place
says what it governs, and the documentation says plainly that **the Windows
desktop app enforces no administrator policy**. `managed_file()` in core
does not change; if the desktop gains a policy, whether the two should join
is a decision for that change.

*Rejected:* an absent policy meaning none, as elsewhere (silent, for the
reason above); and reading it in the desktop too (changes the desktop, which
the brief forbids).

### 7. Identity

macOS uses the effective uid and `allowed_uids`, as Linux does.

Windows has no uid. The profile gains one key:

```toml
version = 1
allowed_sids = ["S-1-5-21-1111111111-2222222222-3333333333-1007"]
```

- Required on Windows, where `allowed_uids` is refused. Refused on Linux and
  macOS, where `allowed_uids` stays required. A profile names one system's
  users, and a copy on the wrong system fails rather than admitting nobody
  or everybody.
- 1 to 64 entries, in the canonical text form, no duplicates.
- Only user-like SIDs: `S-1-5-21-...` (local and domain), `S-1-12-1-...`
  (Entra), `S-1-5-80-...` and `S-1-5-82-...` (service and application pool
  accounts). Everyone, Users, SYSTEM and the like are refused. A *group* in
  `S-1-5-21-...` looks the same as a user, but the comparison is with the
  token's user alone, so listing a group admits nobody.
- Names are not accepted: resolving one can ask a domain controller, and a
  name can be given to another account.

The schema stays version 1. The key is additive, every existing profile
reads as before, and a 4.1 program given an `allowed_sids` profile refuses
an unknown key.

An administrator's token is refused as uid 0 is on Linux: they could change
the files being judged. That holds where the process is not elevated, since
Microsoft does not take UAC for a security boundary: a process with the
filtered token can come by the full one. So every token is refused that is
elevated, or whose elevation type is not `Default`, a type we do not know
included. `Full` and `Limited` are for accounts with two tokens, which are
administrators and the few others UAC splits (Backup Operators, for one). A
standard user's is `Default`.

### 8. Libraries

`unsafe_code` stays forbidden, and no new crate holds any. The brief rules
out an unsafe adapter of our own, so each native call comes from a library:

| Need | Library and API | Evidence |
|---|---|---|
| macOS descriptors | `rustix` 1 (in the tree): `openat`, `statat`, `fstat`, `fstatfs`, `getpath`, `process::geteuid` | type-checked |
| `O_SEARCH`, mount flags | `libc` 0.2 (in the tree), constants only | type-checked |
| macOS ACL | `calcifer-macos-acl` 0.1.0, that version alone: `read_acl(BorrowedFd)`, `Entry { tag, flags, permissions }` | type-checked; source read |
| Windows open, share mode | std `OpenOptionsExt::{access_mode, share_mode, custom_flags}` | type-checked |
| Windows identity, links, attributes | `winapi-util` 0.1 (in the tree): `file::information` | type-checked |
| Windows final path | std `fs::canonicalize`, called while the pins are held | type-checked |
| Windows owner and DACL | `win-authorization-sys` 0.1: `get_security_info(BorrowedHandle, ObjectType::FILE, OWNER \| DACL)`, then `as_bytes()` | type-checked; source read |
| Windows user | `win-security-identifier` 0.2: `StackSid::get_current_user_sid`, then `as_bytes()` | type-checked; source read |
| Windows elevation | `check_elevation` 0.3: `is_elevated` | type-checked; source read |
| Windows elevation type | `nt-token` 0.5.0, that version alone: `OwnedToken::from_current_process(TOKEN_QUERY)`, then `elevation_type()` | type-checked; source read |
| Windows system drive, volume | `winsafe` 0.0.29, feature `kernel` alone: `GetSystemDirectory`, `GetDriveType`, `GetVolumeInformation` | source read |

`win-authorization-sys` returns an owned copy of the self-relative security
descriptor, whose layout is specified (R13). `acl.rs` parses those
bytes in safe Rust, with every offset and length checked. That keeps the
library to a single call, makes the unknown entry types of §4 visible to our
code, and lets the parser be tested on Linux with hostile bytes.

**The risk, plainly.** `win-authorization-sys` was first published in
October 2026, has one author, and few users. The alternatives are worse for
this use:

| Rejected | Why |
|---|---|
| `windows-permissions` 0.2.4 | Last pushed June 2023. `Ace::ace_type()` panics on an entry type it does not know, and `current_process_sid()` casts a `Vec<u8>` to `TOKEN_USER` without aligning it. Adds `winapi` 0.3, which is not in our lock. |
| `winsafe`'s `GetTokenInformation` | Makes a `Box` of a structure from memory allocated as bytes, which breaks `Box::from_raw`'s contract where the box is made. Its feature, `advapi`, is off. |
| `nt-token` 0.5.0 | Its `user()` casts a `Vec<u8>` to `TOKEN_USER` without aligning it. |
| `seaworthy-fsguard` 1.0.0 | Closest in purpose, but needs Rust 1.100; the workspace is on 1.98. Also new, with one author. |
| `windows-acl` 0.3.0 | 2021. |
| `exacl` 0.13 | Used first, and taken out in review: for each entry it calls `mbr_uuid_to_id` and then looks the name up, which macOS answers from its directory service, and that may ask a server. It has no way to read an entry without. `doctor` must connect to nothing. It also reads by path, and drops the permission bits it has no name for. |
| `mac-stat` 1.0.0 | Reads the same bytes, but was published two days before this was written, and holds far more code than the one call. |
| Running `icacls` or `ls -le` | Output is localized and made for people; a program found by path is one more thing to trust. |

The crates are pinned by the lock's checksums and covered by the existing
`cargo audit` job; the RustSec database had no entry for `exacl`,
`win-authorization-sys`, `win-security-identifier`, `check_elevation` or
`winsafe` on 2026-12-25. The plan (Batch 3's library review) records a review
of the exact source of the functions used. If the reviewer will not accept
the crate, Windows waits: the rest of this design does not depend on it, and
there is no weaker check to fall back to.

`calcifer-macos-acl` is one project's internal crate, of 280 lines with no
dependencies. Its source was read whole, and is the same as in its repository
at the commit it names. It calls `acl_get_fd_np`, copies the list with
`acl_copy_ext_native`, checks the size and the count, and gives each entry's
kind, flags and rights as the kernel numbers them. It looks up no name.
Rights without a name are kept, and `acl.rs` refuses them. If the crate goes
away, what it does is small enough to be asked of another library.

What is left is the kernel's: to decide whether a process may open a file,
macOS may ask its directory service which groups that process's user is in.
That holds for every program that opens a file, and cannot be turned off
here.

### 9. Audit

The administrator creates `<root>/audit/<profile>/<identity>`, as in 4.1.
The folders above it are trusted folders, and the last is the workload's
own. The log keeps its schema, WAL mode and retry loop.

- macOS: the last folder is the workload's, mode 0700, with no allow entry
  in its ACL. Files are 0600 with one link. The volume rules of §3 apply.
- Windows: the last folder is owned by an administrator, and its protected
  DACL lets the workload's SID list it and make files, with an inherit-only
  entry that gives it full rights to the files it makes. It cannot remove or
  rename the folder itself, so it cannot put a link in its place. Files
  may be owned by that SID. No other SID may have any access. SQLite creates
  and deletes `-wal` and `-shm` there, so checks on those files share
  `DELETE` too and never block another process's close.

As in 4.1, the workload can damage its own log. The log records use; it is
not evidence against the account that writes it.

### 10. Programs and dispatch

- `tabletist-cli.exe` is a console program, so output, redirected input and
  exit codes are native.
- In the full app on Windows, `tabletist` in a console finds `tabletist.com`
  first, which runs commands itself. `tabletist.exe` is a windowed program;
  a shell neither waits for it nor shows its output. Both stay as they are,
  and the documentation says `tabletist --standalone`, never
  `tabletist.exe --standalone`.
- Help names the running system's paths. Error codes and JSON are the same
  on every system; the only differences are paths inside messages.
- Password files, `--params-stdin` and SQL from stdin accept CRLF where they
  accept LF today. A native test compares.
- Neither program starts a window, reads a keychain or falls back to the
  desktop. `security-framework` stays reachable only through
  `rustls-native-certs` on macOS, as `graph.rs` already states.

### 11. Packaging

- `tabletist-cli-v<version>-<target>.tar.gz` for the two macOS targets and
  `.zip` for the two Windows targets, holding what the Linux archive holds.
  The updater asks for `tabletist-...` archives by exact name and never sees
  these (`tests/update_release.rs` gains the new names).
- macOS: two archives rather than one universal program, because DuckDB
  makes each large and a server needs one. Built in a job with no secrets,
  signed in the existing signing job's manner with the existing secrets.
  A bare program cannot carry a stapled notarization ticket (assumed), so
  Gatekeeper may check online the first time.
- Windows: static C runtime, as the app (`.cargo/config.toml` already sets
  it for both targets). Unsigned, as the app is; SmartScreen may warn, and the page says so.
- `packaging/cli/check.sh` gains `otool -L` and `dumpbin /dependents`
  allowlists. Anything outside the list fails, so a GUI library cannot
  arrive unnoticed.
- Homebrew: a `tabletist-cli` formula template that installs the signed
  archive. winget: a manifest template for a portable zip. Both are rendered
  and checked in `packaging.yml` on pull requests and pushes. **No job
  submits or pushes either.**
- Nothing installed is called `tabletist`, `tabletist.exe` or
  `tabletist.com`.
- Uninstalling removes the program. Profiles, policy and audit logs stay,
  and the page says how to remove them.

## Threats and what answers them

| Threat | Answer |
|---|---|
| ACL grants write where the mode bits do not | §3 rule; §4 rights by role |
| Disk mounted with ownership ignored (macOS) | refused, §3 |
| `ProgramData\Tabletist` created first by a user | owner check, §4 |
| Junction or link on the way | opened, never followed; refused |
| Folder renamed between check and use | no one else holds the right; pins, §5 |
| Snapshot replaced before SQLite opens it | pin and identity, §5 |
| `subst` drive, 8.3 name, case variant evades a policy rule | exact spelling, §2 |
| Environment points elsewhere | no variable is read, §4 |
| NULL DACL, unknown entry, unreadable SID | refused, §4 |
| Password file readable by other users | §3, §4 |
| Workload runs as an administrator | refused, §7 |
| Reader believes the policy covers the Windows desktop | separate place, required file, documentation, §6 |

## Tests

Three kinds of evidence, never reported as one another:

1. **Rules**, on every system: ACL rules over tables; the descriptor parser
   over truncated, overlapping and hostile bytes; path syntax.
2. **Native reading**, on that system, without administrator rights:
   `Trust::under` a temporary folder with the test's own user standing for
   the administrator, and real ACLs set with `chmod +a` or `icacls`.
3. **The real place**, on disposable CI runners only.

For the third, the runner's own account cannot be the workload: GitHub's
Windows runners are administrators with UAC off, and macOS and Linux runners
have passwordless `sudo` (R14). The job creates an ordinary local user with
a random password that is never printed, provisions the real root with
synthetic Bookshop data, and runs both programs as that user. The tests run
only when `TABLETIST_STANDALONE_DISPOSABLE=1` *and* `GITHUB_ACTIONS=true`,
and stop if the root already exists, so no one's real profiles are touched.
With `TABLETIST_STANDALONE_REQUIRED=1` nothing may be skipped.

They cover doctor, connections, a bound query and a pinned published run
through both programs; ad hoc SQL denied on a Published-only connection;
revoked and stale pins; each unsafe profile, secret, parent, link and volume
case, with the ACL set for real; malformed profile; missing database; policy
denial, and the missing policy on Windows; sixteen processes on one audit
log; exit codes, redirected input, and paths with spaces. Output is compared
with the Linux transcript, paths aside. PostgreSQL and MySQL stay with the
Linux job: service containers need a Linux runner (assumed), and the driver
code is common.

## Uncertain until run natively

Each has a named test in the plan. A wrong assumption makes a check refuse
too much or needs a design change; none may be settled by loosening a check
to make a test pass.

1. `/Library/Application Support` is root's, mode 0755, with no writing ACL
   entry on a clean macOS, Intel and Apple Silicon.
2. `O_SEARCH` descriptors work with `fstat`, `fstatfs` and `F_GETPATH`, and
   `F_GETPATH` returns `/Library/...` across the firmlink to the data
   volume.
3. The default DACLs of the system drive's root and `ProgramData`, on client
   and server Windows.
4. Not sharing `DELETE` stops rename of each ancestor, and handles for
   attributes alone do not.
5. `ProgramData` cannot become a reparse point while it is not empty.
6. `TokenIsElevated` is true for an administrator with UAC off, for SYSTEM,
   and false for the ordinary test user.
7. An ordinary user can be started from a runner's job with its output
   captured. If not, a scheduled task under that user is used.
8. `windows-11-arm` can build DuckDB. If not, ARM64 is cross-built as the
   app is, its archive is run there, and the report says so.

**Native evidence needs a push.** CI runs on pull requests and pushes, and
neither is authorized in this phase. Until one is, macOS and Windows are
"compiled and rule-tested", and batches 2 and 3 cannot be called verified.

## References

Read 2026-12-25 unless noted.

- R1 xnu `bsd/sys/mount.h`: github.com/apple-oss-distributions/xnu
- R2 xnu `bsd/man/man2/fcntl.2`, `F_GETPATH`
- R3 `chmod.1`, ACL section: github.com/apple-oss-distributions/file_cmds
- R4 learn.microsoft.com, `GetSystemDirectoryW`
- R5 learn.microsoft.com, `KNOWNFOLDERID`, `FOLDERID_ProgramData`
- R6 learn.microsoft.com, `CreateFileW`
- R7 learn.microsoft.com, Null DACLs and Empty DACLs
- R8 learn.microsoft.com, File Access Rights Constants; File Security and
  Access Rights
- R9 learn.microsoft.com, ACE Inheritance Rules
- R10 SQLite `src/os_win.c`, `winOpen`; sqlite.org/wal.html
- R11 learn.microsoft.com, `BY_HANDLE_FILE_INFORMATION`
- R12 learn.microsoft.com, `DefineDosDeviceW`
- R13 MS-DTYP 2.4.6, `SECURITY_DESCRIPTOR` (page read for the
  self-relative form; batch 3 checks the parser against the whole layout)
- R14 docs.github.com, GitHub-hosted runners
- R15 learn.microsoft.com, Well-known SIDs
- R16 crates.io and the published sources of the crates in §8
