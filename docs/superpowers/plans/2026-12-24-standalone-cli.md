# Phase 4.1 plan: standalone read-only access from the command line

The design is `docs/superpowers/specs/2026-12-24-standalone-cli-design.md`;
its section numbers are cited as §n. Batches run in order, each in local
linear commits on `phase4-1-standalone-cli`, each commit passing the checks,
each batch ending at a review gate (Codex) before the next starts. Revised
after design review 00b.

Checks, every batch:

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
RUSTDOCFLAGS='-D warnings' cargo doc --locked --workspace --no-deps
```

with `TABLETIST_TEST_PG_URL`, `TABLETIST_TEST_MYSQL_URL` (53306, then 53307
for MariaDB) set where `ss -ltn` shows the servers, and the report saying
which suites ran and which printed "skipped". `cargo` is
`~/.cargo/bin/cargo`; `CARGO_TARGET_DIR` stays the worktree's own `target/`.
`assets/i18n/update.sh --check` where a desktop string changes;
`cd docs && npm run check` where pages change.

## Batch 1: seams, no behaviour change

Goal: the command surface, the read session, the publication checks and
the policy parser live in GUI-free crates; the desktop works exactly as
before; `tabletist-cli` builds on its own and answers `--version`, `help`,
`help --json` and `completions`.

1. **`crates/tabletist-runtime`** (new, in the workspace). Manifest:
   `tabletist-access`, `tabletist-db`, `tokio` (rt, sync, time, macros,
   signal), `tokio-util`, `serde`, `serde_json`, `toml` (parse, serde),
   `log`; each with its comment, all already in the tree. Modules now:
   - `session`: `CANCEL_AGAIN`, `longer`, `send_cancel` and the stop loop
     of `AppSession::{ended, stopped}` as `session::Stopping` (the
     connection's `CancelHandle`, the call's stop, a revoked token), moved
     from `backend.rs` and `backend/agents.rs`; core's `AppSession` calls
     it. Its tests move with it.
   - `policy::managed`: `managed.rs` moved whole, with what it needs:
     `AgentAccess` and its ordering (`connections.rs`), `MAX_AGENT_ROWS`,
     `MAX_AGENT_TIMEOUT_SECS`, the TOML problem helpers (`Problem`,
     `line_of`, `without_values`) and the log-days bounds as constants.
     `Managed::load` is split into reading and `Managed::parse(path,
     text)`; the desktop's `load` keeps its behaviour over `parse`.
     `Managed::floor` keeps its signature in core (it takes core's
     `Agents`): split into `Managed::ceiling(spec, home) -> Ceiling`
     (runtime) and core's `floor`, which applies a `Ceiling`. Core
     re-exports every moved name at its old path (`crate::managed`,
     `crate::connections::AgentAccess`, …) so no desktop file changes
     beyond `use` lines. `tests/agent_access.rs`'s list of files allowed to
     compare levels gains the moved file.
   - `checked`: `Checked` and `passes` from `backend/agents.rs`, used by
     both gateways.
2. **`crates/tabletist-cli`** (new, lib + `[[bin]] tabletist-cli`).
   Manifest: `tabletist-access`, `tabletist-runtime`, `clap` (derive),
   `clap_complete`, `serde`, `serde_json`, `tokio`, `tokio-util`,
   `unicode-width`; each commented, all in the tree. Move:
   - `src/entrypoint.rs`: `Sub`, `Common`, `KindArg`, `FormatArg`,
     `ReportFormat`, `parse_seconds`, `KEEPING`, `keeps_values`, `asks_for`,
     `redacted` → `tabletist_cli::commands` (`asks_for` takes the
     `clap::Command` it checks against). The root's `Cli` keeps its window
     flags and `#[command(subcommand)] command: Option<Sub>`.
   - `src/entrypoint/help.rs` → `tabletist_cli::help`, generating from a
     `clap::Command` given by the caller; the facts table gains the
     `standalone` column as §2 says, with its test.
   - core's `cli.rs` except `ask` and `unreached` → `tabletist_cli::front`,
     with `trait Asker { fn ask(&self, request: &Request) -> impl
     Future<Output = Outcome> + Send; }`, `asked` over it, `main(invocation,
     asker)`. `cli/output.rs` → `tabletist_cli::output`. `cli/doctor.rs`'s
     `Report`, `Status`, `App`, `text`, `put` and the writing in `main` →
     `tabletist_cli::report`; the desktop checks (`access_enabled`,
     `examine`, `Places`, `app_of`) stay in core.
   - `SKILL.md` and `agent_instructions` stay in core (Settings uses them).
   - core implements `tabletist_cli::front::Asker` for the endpoint
     (`DesktopAsker { dir }`, the old `ask`) and depends on `tabletist-cli`.
   - The `tabletist-cli` binary parses `tabletist_cli::Cli` (no window
     flags; `--standalone` a no-op; `--profile`), answers `--version`
     (`tabletist-cli <version>`), `help`, `completions`; every other
     command, for now, refuses `not_supported` ("not built yet", removed
     in batch 3). No updater, no logger.
3. **`tabletist-access`**: `Service::serve_request` (§3), `serve_cli_at`
   rewritten over it; `Transport::Standalone` (`standalone`). Tests: the
   existing service and CLI tests unchanged; a new one that
   `serve_request` and `serve_cli_at` give the same `Response` and the same
   log entry for each operation over the shop gateway.
4. **Dependency tests** (§1): `tests/interface.rs` in both new crates
   (manifest and sources: no `tabletist_core`, `tabletist_mcp`, `rmcp`,
   `egui`, `eframe`, `winit`, `fastframe`, `keyring`, `zbus`, `rfd`,
   `notify`, `ureq`); `tabletist-cli/tests/graph.rs` over `cargo metadata
   --locked --offline --format-version 1 --filter-platform <host>`
   resolving the normal dependency closure of `tabletist-cli` and asserting
   none of the forbidden packages; core's `tests/interface.rs` updated for
   the moved files. `crates/tabletist-access/tests/secrets.rs` unchanged.
5. **Parity**: a test in `tabletist-cli` that `help --json` of the desktop
   `Cli` is what it was at the base for every command but the new
   `standalone` key (fixture captured from the base build, committed under
   `crates/tabletist-cli/tests/fixtures/help-desktop.json`). `tests/cli.rs`
   and `tests/skill.rs` unchanged and green.
6. **Build alone**: `cargo build --locked -p tabletist-cli` and
   `cargo tree --locked -p tabletist-cli -e normal` recorded in the status
   file.

Commits: (a) runtime crate with `session` and `checked`, core using them;
(b) the policy move and the `load`/`parse` split; (c) `serve_request` and
`Transport::Standalone`; (d) the command surface move and the desktop
asker; (e) the `tabletist-cli` binary and the dependency tests.

Gate: desktop behaviour unchanged (all existing tests), graph clean,
`tabletist-cli --version` works with no GUI libraries in its tree.

### Batch 1 as built

- The desktop doctor's report (`cli/doctor.rs`) stays in core: its types
  are the desktop's checks (settings, endpoint, `Status`). The standalone
  report's types are written in batch 3 in `tabletist_cli::report`.
- There was no facts table in the help JSON at the base: each command's
  entry gains a `standalone` key (`"served"` or `"refused"`), and the
  parity test compares everything else, the version aside, with the
  base's `help --json` and `help <command> --json`
  (`crates/tabletist-cli/tests/fixtures/`).
- `Managed::floor` and `forbids_proposals` became core's `managed::Floor`
  trait over the runtime's `Managed::ceiling`; `Managed::parse(path, text,
  locked)` takes the lock state the caller found.
- The help JSON's `version` is the `clap::Command`'s, and `tabletist-cli`
  takes the workspace's version, so both programs say the release's.
- `tabletist-cli` writes its failures with the `tabletist:` prefix the
  shared front end has; batch 3 names the program there.

## Batch 2: trusted profiles, credentials and the effective policy

Goal: everything up to the database, fail closed, with no path a caller
can make trusted.

1. `rustix` (fs, process; 1.1.5, in the tree) for descriptor walking,
   `O_NOFOLLOW`, `fstat`, `geteuid`; `sha2` (0.11, in the tree) for the
   token and the CA digest. Platform gate: every standalone entry point is
   `cfg(target_os = "linux")`; elsewhere `not_supported` (§2).
2. `trust`: `Root { dir, owner }`, `open_trusted(root, reference, kind) ->
   Result<Trusted, Untrusted>` per §4 (normalize, walk with descriptors,
   open the leaf `O_NOFOLLOW|O_NONBLOCK`, `fstat`, bound, read) and
   `walk_to(path)` for the SQLite snapshot (checks without reading, returns
   device and inode). `Kind`: `Profile`, `Ca`, `Secret`, `Policy` (may be
   absent), `Snapshot`. The shipping root is `Root::fixed()`
   (`/etc/tabletist/standalone`, uid 0); `Root::at(dir, owner)` is
   `cfg(any(test, feature = "testing"))`. Unit tests over built trees: a
   symlink at each level, group/other-writable at each level, wrong owner
   (inside `unshare -r` where possible, else against the running uid as the
   "owner" and another id as "wrong"), a FIFO leaf (no block), a device
   leaf, too large, `..`, absolute outside the root, non-UTF-8, a directory
   replaced by a symlink mid-walk (a hook in the testing API), a secret
   readable by others, absent leaf allowed only for `Policy`, a dangling
   symlink and a missing parent refused for every kind.
3. `policy`: the trusted read of `/etc/tabletist/managed.toml` (§7) over
   `Managed::parse`; rules matched by the exact `Match::matches` with
   `home = None` over the absolute `sqlite_path` (no over-matching, no
   environment);
   `Effective::of(profile, managed, euid)` → the served connections with
   their level, sources, limits, notes and the publications in force
   (`checked`), and the token (§8). Tests: every administrator ceiling at
   Off, Published and Read; `unmatched_off`; `allowed = false`; each way
   `managed.toml` forbids (symlink, dangling, untrusted parent, writable,
   too large, unparsable); genuine absence; a `path = "~/x.db"` rule not matching
   `/home/ci/x.db`, which `unmatched_off` keeps Off; hidden, visible-only and masked rules joining the
   profile's; limits as minima; the token stable across loads and changed
   by each bound field, the CA digest included.
4. `profile`: the v1 schema with `deny_unknown_fields`, per-engine key
   sets, inline SQL only, required numeric `allowed_uids` (no 0), the
   aggregate bounds of §5, the `NAME` pattern; builds each connection's
   `ConnectSpec` (verify-full with CA or literal-loopback disable only; no
   SSH, BigQuery, Redis or Files), `Sources`, limits, the queries' contract
   (`contract::check_contract`, `valid_name`, column kinds), and
   `notes::Notes` from `tables` and `guidance`. Fixtures under
   `crates/tabletist-runtime/tests/fixtures/profiles/` (design,
   Fixtures), one test per refused case and per engine.
5. `tabletist-db`: an entry point that takes TLS roots as bytes
   (`Connection::connect_with_roots` or a `Roots` argument): rustls's
   root store from the bytes for PostgreSQL, `PathOrBuf::Buf` with
   built-in roots disabled for mysql_async. Unit tests that a spec with
   bytes and no `ca_file` path reads no file and trusts those roots alone;
   the desktop's path-based calls unchanged.
6. `secret`: reads a `password_file` through `trust` when asked; strips
   one trailing newline; refuses NUL, empty, non-UTF-8. `Debug` prints
   nothing.
7. SQLite snapshot checks (§6): the walk, the header's journal mode (bytes
   18-19), no `-wal`/`-shm`/`-journal` beside it, the opened file's
   `file_id` equal to the walk's. Tests: each refusal; a snapshot replaced
   between the walk and the open (testing hook) refused.
8. `gateway::StandaloneGateway: Gateway`: `connections()` the Read ones as
   `Listed`, `offered()` Published and Read with their `Approved`,
   `notes()` for Read connections exactly as listed, `open` and
   `open_operation` resolving only the named connection's secret, CA and
   snapshot, then connecting with `Access::ReadOnly`, one connection per
   call, closed when the session drops, wrapped in `session::Stopping`.
   No database is opened by any test in this batch except SQLite in a
   temp tree.
9. Sentinel tests: a secret file holding the sentinel; every refusal's
   message, `Debug` of every runtime type, and the profile errors searched
   for it.

Gate: the denial matrix's rows up to "before a database" pass as unit
tests; no shipping code path takes a root other than `Root::fixed()` (a
source test reads the runtime's non-test code for `Root::at`).

### Batch 2 as built

- `trust::Trust` walks from `/` and trusts uid 0 (`Trust::system()`):
  the CA, password and snapshot paths a profile names may be anywhere, so
  every folder from `/` is checked, not only those under the standalone
  root. Tests take the same walk under a folder and owner of their own
  (`Trust::under`, `cfg(any(test, feature = "testing"))`); a source test
  finds no other caller. The leaf is first opened `O_PATH|O_NOFOLLOW` and
  `fstat`ed, so a FIFO or device is never opened for reading; a regular
  file is then opened `O_RDONLY|O_NOFOLLOW|O_NONBLOCK` from its folder's
  descriptor and must have the same device and inode. There is no
  `Snapshot` kind: `Trust::find` checks a snapshot and reads its header.
- No mid-walk replacement hook: each folder is opened from the previous
  one's descriptor with `O_NOFOLLOW`, so a replaced folder is refused or
  never reached. The snapshot is compared with the file the SQLite driver
  opened (`Connection::opened_file`, the driver's own identity with
  `HAS_MOVED`), not walked again.
- `tabletist-db` takes CA certificates as bytes: `CaCertificates` and
  `Connection::connect_pinned` (PostgreSQL and MySQL, verify-full only,
  no `ca_file` path, no SSH, read-only); the desktop's calls are unchanged.
- The token binds the CA file's SHA-256, so `load` reads the CA file of
  each served verify-full connection (certificates are not secrets); an
  untrusted one is `profile_untrusted`. Opening the connection reads it
  again and refuses it if it changed since. Password files and snapshots
  are read only when their connection is opened.
- Every query is checked (`Checked::fault`, which names the failing
  check), an Off connection's too: a failing one is `profile_invalid`.
- On other platforms the standalone module is compiled out but
  `standalone::not_supported()`.

## Batch 3: end to end

1. `tabletist_cli::standalone::Asker`: loads the snapshot (profile,
   policy), opens the audit log (§11), builds `Service` over
   `StandaloneGateway`, asks with `serve_request` at `wire::REVISION`;
   Ctrl+C as §3 (cancel, 5 s bound, second Ctrl+C exits). The desktop
   `tabletist` gains `--standalone`/`--profile` with the conflicts of §2,
   the pre-`intercept` scan in `run()`, and dispatches to the same asker.
   `tabletist-cli`'s binary serves every command of §2.
2. `audit`: the fixed place
   `/var/lib/tabletist/standalone/audit/<profile>/<uid>/`, its parents
   checked by the walk, the leaf the uid's and 0700, never created by the
   process; files created `O_CREAT|O_EXCL|O_NOFOLLOW` 0600 or refused when
   existing with another owner or mode; WAL, 5 s busy timeout, schema
   creation under `BEGIN IMMEDIATE` (`Log` gains an `open_shared` for it;
   the desktop's `open_to_write` unchanged), retention of its own file
   after each record, `required`.
3. `doctor` standalone (§12) through `tabletist_cli::report`: served
   connections only, by name; nothing about Off or administrator-held ones.
4. New refusal codes and `exit_code` rows (design, Denial matrix).
5. Tests through the built binaries (`CARGO_BIN_EXE_tabletist` and
   `CARGO_BIN_EXE_tabletist-cli`), each inside `unshare --user
   --map-root-user --mount` with temp trees bind-mounted over
   `/etc/tabletist`, `/srv/tabletist` and `/var/lib/tabletist` (skipped,
   and said, where the kernel refuses):
   - SQLite Bookshop snapshot: every example command of the design, both
     programs, outputs compared byte for byte between them; every format;
     `--file`, `--stdin`, `--params`; `--param`, `--params-json`,
     `--params-stdin`; limits and truncation; hidden and masked; Published
     `capabilities` answered minimally and `query`, `describe`,
     `describe --guidance`, `search` refused `operations_only`;
     `queries <c> <query>`; a stale `--publication` after the profile
     changes between two invocations; a withdrawn query; a removed
     profile; a removed uid; a lowered access; descriptions and guidance
     served on Read and withheld where hidden, masked or stale; the file's
     bytes and mtime unchanged; a missing file not created.
   - The denial matrix's remaining rows, each.
   - Parity with the desktop: the same Bookshop served by `AppGateway` with
     the equivalent policy (in process, as `tests/cli.rs` does today), the
     same requests through both front ends, the same `Response` JSON and
     the same stdout, refusal codes and exit codes.
   - No fallback and no contact: a listening socket at the desktop's
     endpoint path (HOME and XDG at a temp dir) receives no connection from
     any standalone command; `tabletist` without `--standalone` still
     answers `not_running` there when nothing listens.
   - Concurrency: 16 processes at once on one profile and one audit log,
     each answered, 16 entries; two profiles' logs pruned independently.
   - Timeout (a slow query on SQLite as the existing tests make one),
     Ctrl+C (SIGINT to the child mid-read: exit 130, `cancelled`, audit
     entry), broken pipe (`| head -c1`: exit 0).
   - Servers: PostgreSQL, MySQL, MariaDB with a `tabletist_ci` SELECT-only
     role and `tls = "disable"` on `127.0.0.1`, and a verify-full case
     where the test server offers TLS with a test CA (else skipped and
     said); wrong password and missing secret are `connection_unavailable`
     with no sentinel anywhere.

Gate: every executed assertion listed, every skip named, desktop tests
unchanged.

### Batch 3 as built

- `tabletist_cli::standalone::serve` is the one runner of both programs.
  In order, with nothing read before its step: `mcp`, `propose` and
  `proposal` are `not_in_standalone` (2); `--endpoint` is clap's
  argument conflict (2); elsewhere than Linux, `not_supported`; no
  `--profile` or a malformed name is `invalid_arguments` (2); `doctor`
  examines; then `load`, then the input (`dispatch::build`, moved out of
  the desktop's entrypoint so both programs read arguments, files and
  stdin alike), then the audit log, then `front::main`.
- The desktop's `run()` scans the raw arguments for `--standalone` before
  `fastframe_update::intercept`, so an update's flags beside it are
  clap's unknown argument (2) in either order, and the updater never runs.
  `--profile` requires `--standalone`; `--demo`, `--demo-shot`,
  `--demo-size`, `--relaunch`, `--verbose` and no command are conflicts
  (2). Without `--standalone` nothing changed: a command asks the app and
  answers `not_running` when nothing listens. Help JSON gained the two
  global options; the batch 1 parity fixtures are compared with them and
  the `[OPTIONS]` they add to a usage line set aside.
- `StandaloneAsker` runs each call on a task of its own, so Ctrl+C, which
  lets the front end's future go, cancels the call's token instead of
  dropping it; `Asker::interrupted` waits for the call to end and be
  recorded, at most 5 s or until a second Ctrl+C, before the front end
  says `cancelled` and exits 130. The asker drains `Service::calls()`
  after each request: a call whose entry was not written answers
  `audit_unavailable` and no rows when the profile requires its audit,
  and otherwise is answered with one note on stderr. An audit log that
  cannot be opened is `audit_unavailable` (3) before anything runs when
  required; otherwise the call is answered and logged in memory, with the
  same single note.
- A CA file that cannot be used no longer refuses the profile: `Served`
  keeps the reason per connection, the token binds "unavailable" in place
  of a digest, and the call is `connection_unavailable` (9) at open. The
  profile and its other connections are still served, and `doctor` names
  the problem.
- `Log::open_shared` sets `auto_vacuum` and WAL only where the file is not
  in WAL yet, then makes or checks the schema under `BEGIN IMMEDIATE`. On
  a cold start of many processes, taking a shared lock up to turn WAL on
  is refused at once (SQLite does not wait where two waits would
  deadlock), so the whole setup is tried again with a short varied sleep
  until the same 5 s bound. A unit test opens one fresh file from 16
  threads, 20 rounds; the binary test runs 16 processes.
- `audit::check` makes nothing, for `doctor`; `audit::open` makes the
  three files `O_CREAT|O_EXCL|O_NOFOLLOW` 0600 or checks them, and
  `audit::prune` forgets the profile's days after each call.
- `doctor` (`standalone::doctor::examine`) checks the root, the profile,
  the uid, the administrator, each served connection (snapshot at rest,
  CA readable and a certificate, password file by `fstat` only),
  publications and the audit log. Exit 0 ready, 4 when nothing is served,
  3 when the profile or a required audit log cannot be used.
- The SQLite identity check is `gateway::same_snapshot`, tested with the
  same file, another file and none.
- Binary tests run each command in `unshare --user --map-auto
  --map-root-user --mount` and `chroot --userspec=1000:1000` into a tree
  of the test's, with `/usr` and the library folders bound in. Bind mounts
  over `/etc/tabletist` were not enough: the real `/`, `/etc` and `/var`
  belong to an unmapped root in the namespace, and the walk trusts uid 0
  alone. In the tree the test's files are root's and the program runs as
  uid 1000, at the fixed paths.
- The jail and the scenarios live in
  `crates/tabletist-cli/tests/standalone/` (`jail.rs`, `scenarios.rs`,
  `servers.rs`) and are run twice, each time against a binary Cargo built
  for that test's own package: `tests/standalone.rs` against `tabletist
  --standalone`, `crates/tabletist-cli/tests/standalone.rs` against
  `tabletist-cli`. Neither looks for the other package's binary, so a
  clean `cargo test -p tabletist` needs nothing beside it. The two are
  held alike by one transcript,
  `crates/tabletist-cli/tests/fixtures/standalone-transcript.txt` (29
  asks: stdout, stderr and exit code, the program's own name and
  `took_ms` set aside), which each run must match; `TABLETIST_BLESS=1`
  writes it.
- A jailed test that cannot run says SKIPPED; with
  `TABLETIST_STANDALONE_REQUIRED=1` it fails instead, and so does a server
  test without Podman, openssl or its image. CI's `standalone` job sets
  it, allows unprivileged user namespaces, pulls the three images and runs
  both packages' tests; the workspace job runs them too, skipping where
  the runner refuses.
- Parity with the desktop is through its endpoint: the app's backend
  serves the same Bookshop with the equivalent settings and approvals, and
  23 commands answer alike in exit code, stderr and stdout, publication
  tokens set aside (the app's come from its approval record).
- Servers run in rootless Podman from cached images, never pulled by the
  tests. Each engine proves verify-full against a CA the test makes (the
  server's certificate names 127.0.0.1): answered with that CA,
  `connection_unavailable` with another CA or a file that is no
  certificate, the profile still served. PostgreSQL is also refused before
  it offers TLS; MySQL and MariaDB start with the test certificate.
- Review fixes (03b): a server target carries `ServerEngine` (PostgreSQL
  or MySQL) instead of `Driver`, so no other engine can be labelled,
  matched or tokened as one, and every match on it is exhaustive;
  `tests/engines.rs` also scans `tabletist-runtime` and `tabletist-cli`.
  An audit file with a second name (a hard link) is refused, the rollback
  journal beside the log is checked as its files are, and the log's file
  must be the one checked after SQLite opens it. An entry that cannot be
  written after the log opened (a trigger refusing it, in the test)
  withholds the answer where the audit is required. `tabletist-cli`
  requires a command. Each program's notes and errors begin with its own
  name, and the commands a refusal names are the running program's; no
  refusal suggests another mode.

## Batch 4: packaging, CI and docs

1. `packaging/cli/README-CLI.md` and `packaging/cli/archive.sh` (name
   `tabletist-cli-<tag>-<target>.tar.gz`).
2. `packaging.yml`: a `cli` job on `ubuntu-24.04` without the GUI build
   dependencies: `cargo build --release --locked -p tabletist-cli`, the
   `cargo tree` and `ldd`/`readelf -d` checks (§14), the archive, and the
   container smoke test (`packaging/cli/smoke.sh`, `debian:stable-slim`,
   root provisions as the operator workflow does, `setpriv --reuid=ci
   --regid=tabletist-ci --init-groups --reset-env` runs as `ci`, `strace`
   for bind, listen, clone, fork and exec, the process list after). Its
   paths go in both triggers. `ci.yml` builds `tabletist-cli` on macOS and
   Windows (clippy and unit tests already run workspace-wide there), where
   it refuses standalone at run time.
3. `release.yml`: the CLI archive for Linux x86_64 and aarch64, beside the
   app's, after confirming in fastframe-update's source that asset
   selection is by exact name (else the archive stays out of
   `checksums.txt` and the gap is reported). Not run: no tag, no release.
4. `AGENTS.md`: the new crates in Architecture, `tabletist-cli` in the
   release rules, the standalone checks.
5. Website: a page `standalone-command-line.md` (install, provision, the
   trust model and its limits first, the example profile, the operator's
   commands, revocation, CI usage, troubleshooting by code, Linux only),
   the command line page's mode note, `files-and-command-line.md` (the
   root, the audit place), `administrator-policy.md` (it governs standalone
   too, and is read strictly there), the sidebar; `npm run check`.
6. `skills/tabletist/SKILL.md`: the standalone section (§13);
   `tests/skill.rs` reads `tabletist-cli` lines too.

Gate: the packaged binary, built alone, runs as a non-root user in the
clean container; the evidence of §16 is attached to the status file.

### Batch 4 as built

- `packaging/cli/`: `archive.sh` packs `tabletist-cli-<tag>-<target>.tar.gz`
  (Linux targets only; `tabletist-cli`, `README-CLI.md`, `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, no portable marker; names sorted, owners and
  times fixed, `gzip -n`, so the same files give the same bytes, and the
  listing is checked). `check.sh` holds a built binary to the plan:
  `cargo tree -p tabletist-cli -e normal` with none of the forbidden
  packages, `readelf -d` needing only libc, libm, libgcc_s, libstdc++ and
  the loader with no RPATH or RUNPATH, `ldd` resolving nothing else, and
  `--version` saying `tabletist-cli <workspace version>`. `smoke.sh` runs
  as root in `debian:stable-slim`: no desktop library, bus or keyring
  before or after it installs strace, sqlite3 and setpriv; it installs
  the archive and provisions as the operator workflow does, then runs
  every example and refusal as `ci` through `setpriv --reset-env`
  (revocation by `allowed_uids` included) and four commands under
  `strace -f`: one execve, no bind, listen or accept, no fork, every
  clone3 a thread; no process of `ci` left; the audit log `0600 ci`, one
  link, at least ten calls.
- `packaging.yml`: a `cli` job for both Linux targets (the plan named
  x86_64 alone), on runners where nothing installs the GUI's build
  dependencies: build alone, `check.sh`, `archive.sh`, `smoke.sh` under
  `docker run`. Its paths (`crates/tabletist-cli/**`,
  `crates/tabletist-runtime/**`, the access and db manifests) are in both
  triggers.
- `release.yml`: a `cli` job of its own (not a step of `build`, which
  installs the GUI's build dependencies), both Linux targets, `check.sh`
  then `archive.sh` with the tag, uploaded as `cli-<target>`; `sign`
  needs it, so the archives are in `checksums.txt` and the release.
  fastframe-update v0.20.0 (`release.rs`) selects an asset with
  `asset.name == name` and its checksum by exact file name, and the AUR,
  Homebrew, winget and COPR renderers match exact names too, so no
  updater or package takes the CLI's archive for the app's.
  `tests/update_release.rs` packs it for both targets and checks its
  name, folder, missing marker and repeatable bytes; `tests/licences.rs`
  reads `archive.sh`. Not run: no tag, no release.
- `ci.yml`: the workspace `test` job already builds `tabletist-cli` and
  runs its tests on macOS and Windows; `crates/tabletist-cli/tests/elsewhere.rs`
  (not Linux) proves there that it says its version and help and refuses
  `connections`, `doctor` and `query` with `not_supported` (2), nothing
  on stdout. The `standalone` job is pinned to `ubuntu-24.04`; instead of
  the global `kernel.apparmor_restrict_unprivileged_userns=0` it loads an
  unconfined AppArmor profile allowing `userns` for `/usr/bin/unshare`
  and `/usr/bin/podman` alone, and only where the restriction is on and
  Ubuntu ships no profile for the program; it checks `unshare` and
  `podman info` before any test, and pulls each image once, by name, with
  retries.
- The transcript's generator joins entries with one blank line and ends
  with one newline, lines right-trimmed: `git diff --check` is clean.
- Website: `standalone-command-line.md` (scope, trust model and its
  limits first, install and coexistence, provisioning, the password file,
  the database role, the profile, commands, CI, the audit log, revocation,
  the policy, codes, moving from the app), in the sidebar after Command
  line; a mode note on `command-line.md`; the fixed places and
  `--standalone --profile` on `files-and-command-line.md`; the strict
  standalone reading on `administrator-policy.md`; the archive on
  `download.md`. The pages name no version. `tests/skill.rs` reads the new
  page and parses each `tabletist-cli` line (also after `sudo -u NAME`)
  with that program's own clap definition, and requires `--profile` on
  every standalone example; `tabletist-runtime`'s `tests/profiles.rs`
  reads each profile the page shows.
- Skill: a section "Without the app: a provisioned profile" before the
  exit codes, as §13 has it; the agent instructions Settings copies stay
  the app's (tested).
- `AGENTS.md`: the two crates, the explicit-mode rule, the standalone
  checks and the required gate, `tabletist-cli` among the packages whose
  `Cargo.lock` version line moves, and the CLI archive in the release.
- Local evidence (no tag, no push): the host's release build links
  glibc 2.44, newer than Debian 13's, so the smoke test's binary was
  built with `--locked --offline` in `rust:1-bookworm` (glibc 2.36, its
  rustc 1.100.1 for the pinned 1.98.0, whose host build cannot run
  there), with the source and the cargo caches mounted read-only; CI
  builds on Ubuntu 24.04 with the pinned compiler.

## Batch 5: verification

Codex reads the whole diff, reruns the checks and the server suites,
requests corrections through Rex; each correction is its own commit with
its regression test.

### Batch 5 review corrections (on 4773db1d)

1. **Help teaches the program that is running.** `help::standalone_command`
   rewrites the shared clap tree for standalone mode: abouts, notes and
   examples of its own (`tabletist-cli --profile ci …` or
   `tabletist --standalone --profile ci …`, connections `bookshop` and
   `shop`), a local-only `doctor`, refused commands marked
   `Not available in standalone mode` with no examples. `--help`,
   `help CMD`, `help --json` and `help CMD --json` of both programs use
   it; plain `tabletist` is as it was. Tests:
   `crates/tabletist-cli/tests/help.rs` (both clap paths, JSON, every
   example parses, completions), `help::tests`, and
   `entrypoint::tests::the_standalone_help_teaches_standalone_mode`.
   Deviation: `tabletist --standalone completions SHELL` still writes the
   desktop program's script, which serves both of its modes; the
   standalone program's own script is standalone's.
2. **doctor proves a password file usable.** `Trust::look` refuses an
   empty password file (`Untrusted::Empty`) and opens the file read-only
   through the walk, as the call will, then closes it unread (no byte is
   read; the access time is unchanged). A served connection whose check
   fails makes the verdict unavailable (3), with an action naming it.
   The call's own `connection_unavailable` now says the gateway's reason
   (`Tabletist could not open db: … cannot be read (…)`) in place of the
   app's "open it in Tabletist". Tests: a unit test of `look`, the doctor
   verdict test, and the jailed
   `doctor_finds_a_password_file_the_workload_cannot_use` (root:root 0600
   and empty refused as uid 1000; root:1000 0640 ready); `smoke.sh` repeats
   it with `setpriv` on Debian.
3. **The website's example runs.** `servers.rs` runs every standalone
   command line on the page, as written, against the page's own profile,
   its `GRANT` and its permissions (password file and snapshot
   root:group 0640) on PostgreSQL 17 with verify-full; `monthly_revenue`
   answers the Bookshop's December (2 orders, 170.92); the descriptions
   and guidance are sent. `ci.toml` is the page's block, byte for byte.
   What running it found and changed:
   - A query column's `kind` is the database's type word (`int8`,
     `numeric`, `text`, `date`), as the app's publications record it and
     the run compares; the `tabletist_access::Kind` words could never
     match `count(*)` or a SQLite `DATE`. Deviation from spec §5, which
     now says so.
   - `AS orders` beside the table `orders` reads to the masking guard as
     the table's whole row: the example says `AS order_count`.
   - `hidden` named tables the page's least-privilege role cannot see,
     which makes the connection unavailable: dropped from the example.
   - Descriptions are never sent for a table with a masked column: the
     example describes `books`, not the masked `orders`.
   - The SQLite query joins `authors` (the Bookshop has no `author` or
     `year` column); the GRANT names `orders, books, authors`.
   Docs: glibc 2.39 (Ubuntu 24.04) and no musl; install snippets with
   `TAG`/`TARGET` variables; why the workload needs read access, and that
   root:root 0600 is unreadable to it; the optional audit log; clap's
   parse errors are text, not JSON. The skill: standalone mode only when
   the person or administrator chose it and named the profile, before any
   command, `doctor` included; never guess, never switch; no ad hoc SQL
   on the published `shop`.
4. **Redaction.** The jailed `a_mistaken_run_never_says_its_values_back`
   sends a sentinel through `run`'s mistakes (unknown flags, an extra
   word, a bad `--limit`, malformed and mistyped values), with and
   without `--format json`, to both programs: exit 2 or a refusal, never
   the sentinel, and none in the audit log. As designed, clap's words for
   other commands' mistakes may repeat an argument (`query`'s SQL is
   logged anyway).

5. **Refusals say the profile, not the app (05c).** Standalone mode
   presents two codes in its own words, in tabletist-cli
   (`standalone::linux::standalone_words`), leaving the code, the exit
   and the shared `tabletist-access` text the app's endpoint says
   untouched: `operations_paused` names the query as the profile does
   and asks the administrator to correct it in the profile (no
   "published again in Tabletist"); `connection_unavailable` says the
   gateway's reason where it has one, and otherwise sends the reader to
   the profile's doctor and the administrator ("its agent settings are
   looked at in Tabletist" becomes the profile's hidden and masked lists;
   "Open it in Tabletist to see why" becomes the doctor). Every other code
   is said as it was. Tests: the unit test
   `a_refusal_sends_the_reader_to_the_profile_not_the_app`; jailed, for
   both programs, the paused run's words and
   `a_hidden_table_the_user_cannot_see_sends_the_reader_to_the_administrator`;
   the app's words pinned over its own gateway in
   `crates/tabletist-access/tests/published.rs`
   (`columns_that_changed_pause_the_query`,
   `what_is_hidden_or_masked_holds_for_a_publication_too`) beside the
   existing pins of "Open it in Tabletist" (`refusal.rs`,
   `tabletist-mcp/tests`).

## Risks

- Moving `managed.rs` touches the desktop's policy code: the re-exports
  keep paths, and the existing managed tests move with it unchanged.
- The CA-bytes entry point is new code in `tabletist-db`'s TLS setup; the
  desktop keeps the path-based one.
- `Log`'s first-open race (§11) is new code in the access crate.
- `cargo metadata` in a test needs the registry index offline; the test
  runs with `--offline` and `--locked`, and skips with a message if cargo
  cannot resolve offline (CI has the index).
- `unshare` may be refused on some CI kernels: those tests skip and say
  so; the container smoke test is the binding evidence.
