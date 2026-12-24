# Phase 4.1: standalone read-only access from the command line

A developer on a fresh Linux server installs a command-line-only Tabletist,
an operator provisions a trusted profile, and a workload runs discovery,
parameterized reads and approved published queries. One process handles
one command and exits. No running Tabletist, no GUI library, no graphical
session, no desktop keyring, no local service, no daemon.

```
tabletist --standalone --profile ci doctor --format json
tabletist --standalone --profile ci connections
tabletist --standalone --profile ci capabilities bookshop
tabletist --standalone --profile ci search bookshop order
tabletist --standalone --profile ci query bookshop 'SELECT count(*) FROM orders' --format json
tabletist --standalone --profile ci queries bookshop
tabletist --standalone --profile ci queries bookshop monthly_revenue
tabletist --standalone --profile ci run bookshop monthly_revenue --param month=2026-11-01
tabletist --standalone --profile ci describe bookshop --guidance
tabletist-cli --profile ci query bookshop 'SELECT 1' --format json
```

(`queries <connection> <query>` is how one publication is inspected;
there is no `inspect` command. `describe <connection> --guidance` lists
guidance.)

The plan that carries it out is
`docs/superpowers/plans/2026-12-24-standalone-cli.md`. The phases before it
are `2026-12-19-universal-read-access-design.md` (#491),
`2026-12-20-cli-first-access-design.md` (#495),
`2026-12-21-published-queries-design.md` (#500) and
`2026-12-22-proposed-changes-design.md` (#501). Phase 4.2 (a service, a
listener, an approval inbox for servers) is out of scope.

Revised after design review 00b (2026-12-24): Linux only, numeric
`allowed_uids`, required audit by default, Files deferred, a trusted chain
for `managed.toml` and for SQLite snapshots, inline SQL only, verify-full
with an explicit CA only, a fixed per-profile audit place, provisioned
descriptions, corrected Published capabilities, aggregate bounds, and
corrected operator commands.

## What exists (read from the code at 71606dba, 2026-12-24)

### The dependency graph

Normal dependencies, Linux x86_64, `cargo tree --locked -e normal`, unique
package names:

| Package | Crates in its tree | Desktop or GUI crates in it |
|---|---|---|
| `tabletist` (root, the desktop binary) | 548 | egui, eframe, winit, glow, wayland, x11rb, rfd, zbus, secret-service, keyring-core, fastframe-*, notify, ureq, rmcp, … |
| `tabletist-core` | 444 | egui, fastframe-dirs, fastframe-i18n, fastframe-theme, fastframe-update, keyring-core, notify, rfd, rmcp, secret-service, ureq, wayland-client, zbus |
| `tabletist-access` | 337 | none |
| `tabletist-db` | 336 | none |

Edges between the workspace's crates and the heavy ones (an arrow is
"depends on"):

```
tabletist (bin) ──> eframe, egui, winit, fastframe-*, rfd, tabletist-menubar
tabletist (bin) ──> tabletist-core
tabletist (bin) ──> tabletist-access
tabletist (bin) ──> tabletist-db
tabletist-core  ──> egui, fastframe-theme/i18n/update, keyring-core (+ zbus, secret-service on Linux),
                    rfd, notify, ureq
tabletist-core  ──> tabletist-mcp
tabletist-core  ──> tabletist-access
tabletist-core  ──> tabletist-db
tabletist-mcp   ──> rmcp
tabletist-mcp   ──> tabletist-access
tabletist-mcp   ──> tabletist-db
tabletist-access ─> tabletist-db
```

So the command line today lives in the GUI-linked crates:

- **Command definitions**: `src/entrypoint.rs` (`Cli`, `Sub`, `Common`,
  `parse`, `redacted`, `command`) and `src/entrypoint/help.rs` (help JSON,
  facts table). Root crate: links eframe.
- **Front end**: `crates/tabletist-core/src/cli.rs` (`Invocation`, `Format`,
  `exit`, `exit_code`, `Failed`, `Outcome`, `main`, `asked`, `ask`, value and
  statement readers), `cli/output.rs` (every format, 2105 lines),
  `cli/doctor.rs` (the desktop doctor). Core: links egui, keyring, rmcp.
- **Transport**: `cli::ask` greets the app's endpoint
  (`endpoint::reach::greet_telling`, HMAC proof), sends one
  `wire::Request`, reads one `wire::Response`. Every command funnels through
  `ask(dir, request) -> Outcome`; `run` asks `inspect` then `run`.
- **Execution**: `tabletist_access::Service::serve_cli_at` reads the line
  and calls the private `Service::cli_call`, which runs `requests::run_by`
  inside `Service::call` (call counting, session stop, client cancel, log
  record). This is the one pipeline every program's call takes.
- **Routing for Published connections** (`requests.rs::operations`, a
  session of revision 3 or more): `capabilities` on a Published name
  answers `Response::Offered` (the minimal `PublishedInfo`); `schemas`,
  `tables`, `describe`, `describe --guidance`, `search` and `query` answer
  `operations_only`; `connections` lists Published connections in
  `published` beside the Read ones; `queries` (list and one) and `run`
  serve publications on Published and Read connections.
- **Gateway**: `tabletist-core/src/backend/agents.rs` `AppGateway`
  implements `tabletist_access::Gateway`. `open_quietly` resolves secrets
  (keyring read quietly, password command, `Ask` refused) and calls
  `tabletist_db::Connection::connect_with(spec, secrets, host_keys,
  Access::ReadOnly)`. `AppSession` wraps the connection: `ended`/`stopped`
  resend the database's cancel with growing pauses
  (`backend::{CANCEL_AGAIN, longer, send_cancel}`) and never drop a
  statement's future half way. `notes()` gives the descriptions shared with
  programs only for a connection served for reading exactly as listed.
- **Descriptions** (`tabletist-access/src/notes.rs`): `Notes { tables:
  [TableNote { schema, table, text: Said { text, shape }, columns:
  [ColumnNote { name, kind, text }] }], guidance: [GuidanceNote { title,
  text, about: [Place { schema, table, column, shape }] }] }`. Each is
  checked again when sent (`operations`): the table found and not hidden,
  masking no column and reading no masked one, of the shape it had; a
  column not masked and of its type; guidance only where every object it
  is about passes.
- **Policy**: `crates/tabletist-core/src/managed.rs` reads
  `/etc/tabletist/managed.toml` (macOS `/Library/Application
  Support/Tabletist/managed.toml`, none on Windows). `Managed::load` reads
  the path with `std::fs::read_to_string`: it follows symlinks, reads
  without a bound, and treats any `NotFound` (a dangling symlink, a missing
  parent) as no policy. `locked()` walks with `symlink_metadata` and
  `held_by_root` (`!link && uid == 0 && mode & 0o022 == 0`) but only
  reports; an unlocked file applies. `Match::matches` expands `~` in a path
  rule's target (the connection's own SQLite path or Files source)
  against the home directory it is given; a rule's pattern is matched as
  written, `~` included. It depends on
  `connections::{AgentAccess, Agents}` and `connections::file` helpers, so
  it cannot be used without core today.
- **Authorization**: the desktop's grants are the approval record
  (`approvals.json`) verified against a keyring anchor; without a keyring a
  review runs at every start and nothing persists. Nothing about it works
  without a desktop session, by design.

### Driver facts that matter for a server

- SQLite opens `SQLITE_OPEN_READ_ONLY` without `SQLITE_OPEN_CREATE`
  (`sqlite.rs:1018`), refuses a missing file (`is_file`), names a relative
  `file:` path `./file:` so no URI is read (`plain_file_name`), and sets
  `query_only` and `trusted_schema = OFF`. It opens the path itself, so
  symlinks on the way are followed, and a WAL database needs `-wal` and
  `-shm` beside it.
- TLS (`tls.rs`): `Disable`, `Prefer` and `Require` accept any certificate
  (`NoVerify`). `VerifyCa` needs a CA file and ignores only the name.
  `VerifyFull` with a CA file uses that file alone; without one it calls
  `rustls_native_certs::load_native_certs`, which honours `SSL_CERT_FILE`
  and `SSL_CERT_DIR`. Both read the CA file again by path at connect.
- MySQL (`mysql.rs::ssl_opts`): with a CA file, `SslOpts::with_root_certs
  ([path])` and `with_disable_built_in_roots(true)`, so mysql_async
  0.37.1 (`io/tls/rustls_io.rs::build_tls_connector`) trusts that file
  alone and not its bundled `webpki_roots`; it reads the file at connect.
  `PathOrBuf` also takes bytes. Without a CA file and `VerifyFull` it reads
  the system roots as above; `Prefer`/`Require` keep the bundled list and
  accept invalid certificates.
- tokio-postgres and mysql_async read no environment, no `~/.pgpass` and
  no `~/.my.cnf`; mysql_async sets no local-infile handler, so `LOAD DATA
  LOCAL` is refused by the client.
- BigQuery (`bigquery.rs:227`) uses a key file by path, or else Google's
  application default credentials (an environment variable, a gcloud
  folder in the home directory, the metadata server).
- Files (DuckDB) fence each session (`allowed_paths`,
  `enable_external_access = false`, `lock_configuration = true`) and
  disable autoload, but Excel and attachments `INSTALL` readers from
  DuckDB's servers into an extension directory that is the user's
  `~/.duckdb` unless the app set one, and a Files source names folders and
  globs whose contents any writer of the folder decides.
- SSH reads `~/.ssh/config` (`ssh_config.rs`), may run `ProxyCommand`
  through `$SHELL`, and uses the agent.
- Redis is never an agent's (`agentable`), and the access crate has no SQL
  for it.

### Startup order

`entrypoint::run` calls `fastframe_update::intercept` before clap reads the
arguments: `--apply-update`, `--update-receipt`, `--update-error` and
`--update-failure` are acted on first.

## Decisions

### 1. Crates

Two new crates. Neither depends on `tabletist-core`, `tabletist-mcp`,
`rmcp`, egui, eframe, winit, fastframe, a keyring store, zbus, rfd, notify
or ureq.

```
tabletist (bin)        ──> tabletist-core          (desktop, unchanged in what it links)
tabletist (bin)        ──> tabletist-cli (lib)
tabletist (bin)        ──> tabletist-runtime
tabletist-core         ──> tabletist-cli (lib)     (the desktop Asker, the report types)
tabletist-core         ──> tabletist-runtime       (managed policy, read session, publication checks)
tabletist-cli (lib+bin)──> tabletist-runtime
tabletist-cli          ──> tabletist-access
tabletist-runtime      ──> tabletist-access
tabletist-runtime      ──> tabletist-db
tabletist-access       ──> tabletist-db
```

No cycle: `tabletist-cli` and `tabletist-runtime` never depend on core or
MCP; core may depend on them.

- **`crates/tabletist-runtime`**: trusted orchestration without a desktop.
  `trust` (the descriptor walk and bounded reads), `profile` (schema,
  loading), `secret` (secret files), `policy` (the administrator's policy,
  moved here from core, its trusted reading, and the effective policy),
  `checked` (the publication statement checks, moved from core),
  `gateway` (`StandaloneGateway: Gateway`), `session` (the read session and
  its cancel loop, shared with core's `AppSession`), `audit` (the
  standalone log's place and retention), `doctor` (the standalone checks).
  It is the only new crate that names `ConnectSpec` and `Secrets`; it never
  names a keyring.
- **`crates/tabletist-cli`**: the shared command surface. `commands`
  (clap `Sub`, `Common`, value parsers, `redacted`), `help` (help JSON from
  a given `clap::Command`, the facts table), `front` (`Invocation`,
  `Format`, `exit`, `exit_code`, `Failed`, `Outcome`, the value and
  statement readers, `main` over an `Asker`), `output` (every format),
  `report` (doctor's report types and writers), `standalone` (the
  in-process `Asker`). Its binary, `tabletist-cli`, is standalone only.
- **What moves, and from where**: `src/entrypoint.rs`'s `Sub`, `Common`,
  `KindArg`, `FormatArg`, `ReportFormat`, `parse_seconds`, `redacted`,
  `asks_for`; `src/entrypoint/help.rs`; core's `cli.rs` except `ask`
  (desktop transport) and `cli/output.rs`; the report half of
  `cli/doctor.rs`; `managed.rs` with the minimum it needs (`AgentAccess`,
  the agents' row and timeout bounds, the TOML problem helpers),
  re-exported from core under the old paths so the desktop's code does not
  change; `backend::{CANCEL_AGAIN, longer, send_cancel}` and the stop loop
  of `AppSession`; `Checked` and `passes`.
- **What stays**: the desktop transport (`endpoint`, `reach`, `greet`), the
  desktop doctor's checks (`settings.toml`, the endpoint, `Status`),
  `AppGateway`, approvals, the keyring, MCP. Core implements
  `tabletist_cli::front::Asker` for the endpoint. The desktop's reading of
  `managed.toml` is unchanged in what it decides (§7 adds a stricter reader
  for standalone only).
- **Dependency regression tests**: each new crate gets a
  `tests/interface.rs` that reads its manifest and sources (as
  `tabletist-access`'s does) for the forbidden names above; the access
  crate's `tests/secrets.rs` stays as it is; a new `tests/graph.rs` in
  `tabletist-cli` runs `cargo metadata --locked --offline --format-version
  1` (from `CARGO`) and fails where the resolved normal dependency graph of
  the `tabletist-cli` package reaches a forbidden package (egui, eframe,
  winit, glow, glutin, wayland-*, x11rb, x11-dl, gtk*, zbus,
  secret-service, keyring-core, *-keyring-store, security-framework, rmcp,
  fastframe-*, rfd, notify, ureq, tabletist-core, tabletist-mcp,
  tabletist-menubar, tabletist-appkit). One exception, the same in
  `graph.rs`: on macOS, `security-framework` may be reached through
  `rustls-native-certs` alone, which reads the system's trust store for
  the database drivers' TLS; any other route to it fails. The Linux
  tree that `packaging/cli/check.sh` reads never has it, so there it
  stays forbidden outright. CI repeats it with `cargo tree` and
  the packaged binary's `ldd` (§14).

### 2. Modes and dispatch

- `tabletist` gains a global `--standalone` and `--profile NAME`.
  `--profile` requires `--standalone`. Without `--standalone`, every
  command behaves exactly as today, including when the desktop is not
  running: `not_running`, exit 3, no fallback.
- `tabletist-cli` is standalone always. It accepts `--standalone` as a
  no-op, so one command line works with either program, and has no window,
  demo, relaunch or update options.
- **Explicit and deterministic.** The mode is chosen by the flag or the
  program, never by what is running, what failed, an environment variable
  or a file. A standalone command never computes the desktop's endpoint,
  never reads `settings.toml`, `connections.toml`, `approvals.json`,
  `queries.json`, `descriptions.json`, the keyring or the desktop's log, and
  never contacts the app, whether or not it runs. A desktop command never
  falls back to standalone after an IPC error, a refusal, a missing secret
  or a policy failure.
- **Update flags first.** `run()` scans the raw arguments for a top-level
  `--standalone` before `fastframe_update::intercept`. Where it is there,
  `intercept` is not called and clap reads the line: the update flags are
  not clap's, so `--standalone --apply-update x` is an unknown argument,
  exit 2. An update's helper never passes `--standalone` (it relaunches
  with the old arguments, which open a window and cannot be standalone).
- **Conflicts**, refused by clap (exit 2) before anything is read:
  `--standalone` with `--demo`, `--demo-shot`, `--demo-size`, `--relaunch`,
  `--verbose`; any command's hidden `--endpoint` with `--standalone` (also
  in `tabletist-cli`); `--standalone` without a command (it would open the
  window).
- **`--profile` is required** for every command that reads a profile; its
  absence is `invalid_arguments`, exit 2: "Standalone mode needs --profile
  NAME, the profile your administrator provisioned." There is no default
  profile and no variable that names one.
- **Platforms**: Linux only. On macOS, Windows and every other system,
  each standalone command that needs a profile is refused `not_supported`,
  exit 2 ("Standalone mode is available on Linux only in this version"),
  before anything is read. `help`, `completions` and `--version` work
  everywhere. A later phase may add a platform once its checks are shown
  to hold (ACLs on Windows; macOS's root-owned paths with its own tests).
- **Commands in standalone mode** (Linux):

| Command | Standalone | Notes |
|---|---|---|
| `connections` | served | Read connections, then Published ones in `published`, as a revision 4 session |
| `capabilities` | served | Read: the full answer; Published: `Response::Offered`, the minimal capabilities |
| `schemas`, `tables`, `describe`, `search`, `query` | served on Read | `operations_only` on Published |
| `describe <c> --guidance` | served on Read | the profile's provisioned guidance (§7); `operations_only` on Published |
| `queries <c>`, `queries <c> <query>`, `run` | served on Published and Read | publications from the profile (§8) |
| `doctor` | served, its standalone checks (§12) | never opens a database |
| `help`, `help --json`, `completions`, `--version` | served | need no profile |
| `propose`, `proposal` | refused `not_in_standalone`, exit 2 | before the profile is read |
| `mcp` | refused `not_in_standalone`, exit 2 | before anything is read |

  Refused commands say: "`tabletist propose` is not available in
  standalone mode: proposals are approved by a person in the app, and a
  profile serves reads alone." (`tabletist-cli propose` in that program.)
  No refusal suggests another mode or program as a way around it. No
  database is opened, no audit entry is written. Each program's notes and
  errors on stderr begin with its own name, `tabletist:` or
  `tabletist-cli:`. Writes, approvals and an inbox have no command in
  either mode beyond those.

### 3. In-process execution

- `tabletist-access` gains `Service::serve_request(&self, origin: Origin,
  revision: u32, request: &wire::Request, cancelled: &CancellationToken)
  -> wire::Response`: open a session, run the private `cli_call`, apply
  `stopped_or`, close the session. `serve_cli_at` is rewritten over it
  (same behaviour; its tests stay). No listener, no socket, no duplex
  stream, no second process. `Transport` gains `Standalone` (log word
  `standalone`).
- The standalone `Asker` builds `Service::new(StandaloneGateway, audit
  Log, version)` once per process and asks each request with
  `serve_request` at `wire::REVISION`; `run` asks `inspect` then `run` as
  the desktop front end does, so pinning is shared code.
- **One process, one command.** No session is kept between processes. The
  gateway opens a connection for each call and closes it when the call
  lets it go; the process closes everything before it exits. Only the
  connection a request names is resolved: no other connection's secret,
  CA file or database file is opened.
- **Ctrl+C.** The first Ctrl+C cancels the request's token: `Service`
  ends the call's `Stop` (`Why::Client`), the session sends the database
  its cancel until the statement ends, the call is recorded, and the
  command exits 130 with `cancelled`. It does not drop the call's future
  (the desktop front end can, because the app keeps running it). The wait
  is bounded: 5 seconds after the first Ctrl+C, or a second Ctrl+C, the
  process exits 130 at once; the database sees the socket close.
- **Broken pipe, output, stderr**: the shared `output` and `written`,
  unchanged: stdout has the answer, stderr the notes and failures, a reader
  that went away is no failure.
- **Bounds**: connect within `CONNECT_TIME` (moved to the runtime), each
  read within the least of the caller's, the profile's and the
  administrator's limits, `answer::bound` (256 kB), at most
  `MAX_AGENT_ROWS`. Caller input keeps its existing bounds: the request
  as a line at most `MAX_MESSAGE_BYTES` (checked though nothing is sent),
  statements from `--file`/`--stdin` as today, at most 100 values and 100
  kB of them for `run`. The snapshot's memory is bounded by §5's aggregate
  bounds.

### 4. The trusted root and how a profile is chosen

- **Root**: `/etc/tabletist/standalone`, compiled in, as `managed.toml`'s
  path is. No flag, variable or file moves it.
- **Selection**: `--profile NAME`, `NAME` matching
  `^[a-z][a-z0-9_-]{0,62}$`, read from `<root>/profiles/NAME.toml`. No
  `--config` in this phase: a path the caller chooses is a path the caller
  controls. The working directory is never searched.
- **Trusted path** (`trust::open_trusted`), for the profile, the CA file,
  the secret file, the SQLite snapshot (§6) and the administrator's policy
  (§7):
  1. The path is absolute after joining a relative one onto the root, and
     normal: no `.` or `..` component, no empty component, valid UTF-8,
     at most 4096 bytes. A relative reference may not leave the root.
  2. Walk from `/` with descriptors (`rustix::fs::openat` with
     `O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`, then `fstat`): every
     directory, the root included, is not a symlink, is owned by uid 0 and
     is neither group- nor other-writable (`held_by_root`, shared with
     `managed.rs`).
  3. Open the last component with `O_RDONLY | O_NOFOLLOW | O_NONBLOCK |
     O_CLOEXEC` from its parent's descriptor; `fstat` the open file: a
     regular file, owned by uid 0, not group- or other-writable, with at
     most the kind's bound of bytes. A secret file must also give others no
     access (`mode & 0o007 == 0`).
  4. Read through the descriptor at most bound + 1 bytes; more is
     `too_large` for the artifact. The bytes read are what is checked and
     used.
  Because every directory and file on the way is root's and only root can
  write it, a process without root cannot replace any of them between the
  check and the use; the descriptor walk closes the window for a path
  whose components change while it is walked. Only the last component may
  be absent, and only where the kind allows it (the policy file); a
  missing parent, a dangling symlink or any other error is a failure.
- **Bounds per file**: profile 256 KiB; CA file 1 MiB; secret file 4 KiB;
  `managed.toml` 1 MiB. The SQLite snapshot is opened, not read (§6).
- **Bytes, not paths, go to the drivers**: the CA file's verified bytes are
  handed to the TLS setup (rustls's root store for PostgreSQL,
  `PathOrBuf::Buf` for mysql_async), through a new `tabletist-db` entry
  point that takes roots as bytes, so no driver reads the path again. The
  SQLite snapshot is the one file a driver opens by path; its chain is
  root's (§6), and its identity (device and inode) after the open must be
  the walk's.
- **Tests and the fixed root**: the trust checks take the root and the
  trusted owner as arguments in a function under
  `cfg(any(test, feature = "testing"))`; the shipping entry point passes
  the compiled-in root and uid 0, and the `testing` feature is enabled only
  by dev-dependencies (resolver 3), as core's is. Binary tests that need the
  real root run inside a private user and mount namespace
  (`unshare --user --map-root-user --mount`, where the kernel allows it,
  else skipped and said) or a container (§16). There is no environment
  variable, flag or build feature in a release that changes the root or
  the owner.

### 5. The profile, version 1

TOML, strict: unknown keys are refused (`deny_unknown_fields`), a key
twice is refused (the TOML parser), values are bounded. SQL is inline in
the profile, so one file is one approval: there is no SQL file whose
change could pair an old contract with new SQL.

```toml
# /etc/tabletist/standalone/profiles/ci.toml   root:root 0644
version = 1
description = "CI reads of the Bookshop"
# Required: the effective user ids that may use the profile
# (`id -u ci` on the host). Any other uid is refused.
allowed_uids = [997]

[audit]
# Days the audit log keeps a call; the administrator's log_days_min raises
# it. 1 to 3650, default 30.
days = 30
# Default true: a call is answered only once it is in the audit log.
required = true

[connections.bookshop]
engine = "postgres"            # sqlite | postgres | mysql
access = "read"                # off | published | read
host = "db.internal.example"
port = 5432
database = "bookshop"
user = "tabletist_ci"
password_file = "secrets/bookshop.password"   # root:tabletist-ci 0640
tls = "verify-full"            # verify-full | disable (literal loopback only)
ca_file = "ca/bookshop-ca.pem"                # root:root 0644
rows = 500                     # at most 5000
timeout_secs = 10              # at most 60
masked = ["orders.email"]       # said as •••

[[connections.bookshop.queries]]
name = "monthly_revenue"
revision = 3
title = "Orders and revenue in a month"
description = "Orders placed in the calendar month that starts on `month`, and their total."
sql = """
SELECT count(*) AS order_count, sum(total) AS revenue
FROM orders
WHERE placed_at >= $1::date AND placed_at < $1::date + interval '1 month'
"""
parameters = [
  { name = "month", type = "date", description = "First day of the month" },
]
slots = [0]
columns = [
  { name = "order_count", kind = "int8" }, # count(*) is a bigint
  { name = "revenue", kind = "numeric" },
]

# Descriptions for programs: provisioned here, never imported from a
# desktop. Each carries the shape it was written for, as the catalog gives
# it, and none is sent for a table with a masked column (orders, here).
[[connections.bookshop.tables]]
schema = "public"
table = "books"
text = "One row per title in the catalogue."
shape = [
  { name = "id", kind = "integer" }, { name = "title", kind = "text" },
  { name = "author_id", kind = "integer" }, { name = "publisher_id", kind = "integer" },
  { name = "price", kind = "numeric(8,2)" }, { name = "published", kind = "date" },
  { name = "in_print", kind = "boolean" },
]
columns = [{ name = "price", kind = "numeric(8,2)", text = "List price, in EUR, with VAT" }]

[[connections.bookshop.guidance]]
title = "In print"
text = "A book is on sale while in_print is true."
about = [
  { schema = "public", table = "books", column = "in_print", shape = [{ name = "in_print", kind = "boolean" }] },
]

[connections.shop]
engine = "sqlite"
access = "published"
path = "/srv/tabletist/snapshots/shop.sqlite3"   # root:tabletist-ci 0640, chain root's

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = """
SELECT b.title, b.published
FROM books AS b JOIN authors AS a ON a.id = b.author_id
WHERE a.name = ?
ORDER BY b.published
"""
parameters = [{ name = "author", type = "text" }]
slots = [0]
columns = [{ name = "title", kind = "text" }, { name = "published", kind = "date" }]
```

- `version` other than 1 is refused (`profile_invalid`): a later version
  fails closed in this one.
- `allowed_uids` is required, numeric, 1 to 64 entries, each a uid other
  than 0 (the CLI need not and should not run as root; root is refused
  `profile_not_allowed`).
- Connection keys match `^[a-z][a-z0-9_-]{0,62}$`. The key is the name
  programs use; no environment suffix is added.
- `engine = "mysql"` serves MySQL and MariaDB, as the desktop's driver does.
- Each engine takes exactly its own keys (`host`, `port`, `database`,
  `user`, `password_file`, `tls`, `ca_file` for servers; `path` for
  SQLite); another engine's key is refused, not ignored. `files`,
  `bigquery`, `redis` engines and every `ssh*` key are refused
  (`profile_invalid`, §6).
- Queries: the library's rules (`contract::check_contract`, `valid_name`,
  `choices`), `sql` inline, `revision` 1 to 2^53, `columns` with the
  database's word for each column's type, as a run's answer and the app's
  publication record it (`int8`, `numeric`, `text`, a SQLite `date`;
  compared lowercased; 1 to 64 characters, no control character), names
  unique per connection. (Batch 5: the `tabletist_access::Kind` words
  could never match a typed column such as `count(*)`.)
- Descriptions: `tables` (a table's text and shape, its columns' texts and
  kinds) and `guidance` (title, text, 1 to 20 `about` places with shapes),
  as `notes::Notes` holds them; texts at most 2,000 characters.
- **Aggregate bounds**, so a snapshot's memory and work are bounded
  whatever the file holds: the whole profile at most 256 KiB (which bounds
  every sum below it), at most 64 connections, 1,000 queries in all, 100
  kB of SQL a query and 1 MB of SQL in all (a profile cannot reach it under
  256 KiB; the bound keeps the rule if the file bound changes), 100
  parameters a query and 10,000 in all, 100 `choices` a parameter, 2,000
  table descriptions and 2,000 guidance entries in all, 200 columns a
  shape. Breaking one is `profile_invalid` naming the bound.
- Nothing in a profile is a secret, and nothing in it names a secret's
  value. A profile may be world-readable; the docs say so.
- A connection whose access is `off` is parsed and checked, then left out
  entirely: it is not listed, counted or named to the caller (§10).

### 6. Credentials, transport and engines

- **Credentials** come from a **secret file** named by `password_file`:
  a trusted path (§4), others without access, at most 4 KiB, the whole
  file the password, one trailing `\n` (or `\r\n`) removed, UTF-8, no NUL,
  not empty. Read only when the named connection is opened for a call,
  never at load, never by `doctor` (which opens it through the walk as
  the workload, read-only, to prove it can, checks it is not empty, and
  closes it unread), never logged, never in argv, never in an error. A missing,
  untrusted or unreadable secret is `connection_unavailable`, exit 9, with
  the connection's name and the kind of problem.
- **Refused methods**: the keyring, a password asked each time, a password
  command, `PGPASSWORD`-style variables, `~/.pgpass`, `~/.my.cnf`, SSH
  agents, BigQuery's application default credentials. The profile has no
  key for any of them; a desktop connection is never imported. A profile
  never makes Tabletist run a program.
- **TLS**: a server connection is `tls = "verify-full"` (the default) with
  a `ca_file`, required: that CA alone is trusted (no system roots, no
  bundled roots; mysql_async's built-in roots disabled, as `ssl_opts`
  already does with a CA file) and the server's name is checked. The
  verified bytes are what the TLS setup gets (§4). `verify-ca`, `prefer`
  and `require` are refused. `tls = "disable"` is accepted only where
  `host` is the literal `127.0.0.1` or `::1` (no name resolved, no
  `localhost`, no socket path), for a local test server or a private local
  route such as a sidecar proxy that itself verifies; any other host with
  `disable` is refused.
- **SSH tunnels**: refused (`profile_invalid`, "ssh is not supported in
  standalone profiles"). The desktop's SSH reads `~/.ssh/config`, may run
  `ProxyCommand` through `$SHELL` and uses the agent.
- **Inherited environment**: nothing the runtime decides depends on the
  environment, the home directory or the working directory: the root, the
  policy and the audit place are fixed paths (§11), and no driver it opens
  reads a variable or a user file (tokio-postgres, mysql_async, rusqlite;
  TLS roots are the CA file's bytes). The working directory's last
  component is read only as the audit entry's `project` label, as on the
  desktop.
- **Engines**:

| Engine | Standalone | Read guarantee | Notes |
|---|---|---|---|
| SQLite | supported, root-owned snapshot | `SQLITE_OPEN_READ_ONLY`, no `CREATE`, `query_only`, `trusted_schema = OFF`, the access checks | below |
| PostgreSQL | supported | read-only transaction, statement timeout, the access checks | password file, verify-full with CA |
| MySQL, MariaDB | supported | read-only transaction, the access checks, no local infile | the same |
| Files (DuckDB) | deferred, refused | | extensions are installed from the network into a user-chosen folder, and a source's folders and globs are decided by whoever writes them |
| BigQuery | refused | | ambient application default credentials; the key file is read by its SDK by path |
| Redis | refused | | never a program's |

  `Driver` is matched with every variant named where the runtime decides
  (`tests/engines.rs` keeps holding the workspace to it).
- **SQLite snapshots.** `path` is absolute and normal. When the connection
  is opened, the walk of §4 checks every directory from `/` to the file and
  the file itself: root's, neither group- nor other-writable, no symlink
  anywhere, a regular file. Its header must say a rollback journal (bytes
  18 and 19 are 1, not 2: not WAL), and none of `<path>-wal`, `<path>-shm`
  or `<path>-journal` may exist (the directory is root's, so the workload
  cannot make one later). It is opened read-only by its absolute path
  (no `file:` URI can be formed: the path starts with `/`), and the opened
  file's device and inode (`file_id`) must be the walk's. Failing any of
  these is `connection_unavailable` with its kind ("the database file is
  not root-held", "the database is in WAL mode", "a journal file is beside
  it"). The operator publishes a snapshot by writing a new file in the
  root-owned folder and renaming it into place. Tests prove the bytes and
  the modification time do not change and a missing file is not made.

### 7. The effective policy

Default deny. A connection is served only where every one of these lets
it, and is served at the least of them:

1. The profile was found, trusted and parsed, and `allowed_uids` holds the
   process's effective uid (`rustix::process::geteuid`).
2. The profile's `access`: `off`, `published` or `read`
   (`AgentAccess`'s order).
3. The administrator's policy at `/etc/tabletist/managed.toml`, read by
   the trusted walk of §4 (bound 1 MiB) and then by the same parser the
   desktop uses (`Managed::load` is split into reading bytes and
   `Managed::parse(path, text)`; the desktop's reading of the file is
   unchanged). Only a genuinely absent file, where every directory on the
   way is root's and the last component does not exist, is no policy. A
   dangling symlink, a symlink anywhere, a directory or file not root's or
   writable by group or others, a missing parent, an unreadable or
   oversized file, or a file that does not parse **forbids everything**
   (`administrator_forbids`, exit 3). `[agents] allowed = false` forbids
   everything. Each matching rule lowers `access_max`, `rows_max`,
   `timeout_max_secs` and adds its hidden, visible-only and masked lists;
   `unmatched_off` holds an unmatched connection Off. A rule matches by the
   existing, exact `Match::matches` over the `ConnectSpec` the profile
   builds, with `home = None`. `home` only ever expands a `~` in the
   connection's own path, never in a rule's pattern, and a profile's SQLite
   `path` is absolute and normal already, so nothing is expanded and no
   environment is read: the match is the desktop's, exactly. A rule is
   never taken to match what `Match::matches` says it does not (matching
   more would be no restriction under `unmatched_off`: a connection that
   matches a permissive rule escapes it). `log_days_min` raises the audit's days.
   No new key is added to `managed.toml` (an older desktop would find it
   unreadable).
4. The engine is one the table above supports, with its transport rules.

Then, as the desktop serves a connection:

- **Read**: `connections`, `capabilities` (full), `schemas`, `tables`,
  `describe`, `describe --guidance`, `search`, `query`, and the
  connection's publications.
- **Published**: `connections` lists it in `published`; `capabilities`
  answers `Response::Offered` (the minimal `PublishedInfo`: no hidden or
  masked names, no placeholder style); `queries` and `run` serve its
  publications; `schemas`, `tables`, `describe`, `describe --guidance`,
  `search` and `query` answer `operations_only`. This is
  `requests.rs::operations` unchanged.
- **Hidden and masked**: `Sources::person(profile tables, profile masked)`
  plus each matching rule's source, enforced by the same checks.
- **Limits**: rows and timeout are the least of the profile's, the
  administrator's, `MAX_AGENT_ROWS`/`MAX_AGENT_TIMEOUT_SECS`, and the
  caller's `--limit`/`--timeout`, which only lower.
- **Descriptions**: the profile's `tables` and `guidance` become the
  connection's `notes::Notes`, given by `Gateway::notes` only for a
  connection served at Read and exactly as listed (as `AppGateway` does).
  Every existing visibility check applies when they are sent: a hidden
  table's, a masked column's, a table that masks or reads a masked column's,
  a stale one (shape not the catalog's now) and guidance about any such
  object are not sent. Published connections get none, as on the desktop.
  Nothing is imported from a desktop's `descriptions.json`.
- **Proposals**: none. `proposable()` is 0 and `propose` refuses
  `proposals_off`, though the front end refuses `propose` first.

### 8. Publications

A profile's query is a publication in force when its connection is served
at Published or Read and its statement passes, at load, what the
desktop's `Checked::passes` checks (one placeholder per slot, no
`EXPLAIN`, a decimal placeholder as its engine needs, `check_read` with
null values). One that fails makes the whole profile `profile_invalid`,
naming the connection, the query and the check's code: an approval is all
of the file or none of it, never a partial one.

- **Approved**: built from the profile as `tabletist_access::Approved`:
  `publication` (below), `query` (the token, there being no library),
  `connection` (the connection's key), `revision`, `name`, `title`,
  `description`, `parameters`, `slots`, `sql`, `dialect`, `columns`,
  `limits`. Everything `published.rs` does (find by name and token, read
  values against the contract, build `Param`s by slots, `check_read`
  again, compare columns, bound the answer) runs unchanged.
- **The token**: `pub_` and the first 32 hex digits of SHA-256 over
  `tabletist-standalone-publication-v1`, the profile's name, the
  connection's key and the canonical JSON of what the publication binds:
  engine, the connection's target (every field of the `ConnectSpec` the
  profile builds, by the same destructuring the desktop's `Target` uses,
  never a secret), the CA file's SHA-256, the query's name, revision,
  SQL, parameters, slots and columns. The same provisioned query has the
  same token in every process; any change to any of those is a new token,
  so a pin never names other SQL, another contract or another target. The
  SQL is in the profile, which the workload can read (the process reads it
  as that user), so the digest discloses nothing the file does not.
- **Revision**: the operator's number, for people. It pins nothing alone,
  as on the desktop (`--revision needs --publication`). The docs tell
  operators to raise it with each change.
- **Pinning across invocations**: `queries <c> <query>` shows the token;
  `run … --publication TOKEN [--revision N]` refuses `query_changed`, exit
  5, naming the current revision, where the profile now provisions another
  token; `unknown_query`, exit 4, where it provisions none. Within one
  process `inspect` and `run` read one snapshot.
- **SQL never in output**: `queries`, refusals and the audit log of a run
  carry no SQL and no hash but the token, as on the desktop. A Published
  caller cannot use `query`, `describe` or `search`.
- **Columns**: the operator writes them; a run whose columns differ is
  `operations_paused`, exit 9 ("The result's columns changed"), as on the
  desktop.

### 9. Snapshots and revocation

- A process reads the profile and the administrator's policy once, before
  it answers anything, and decides everything from that snapshot. The
  named connection's CA file, secret file and SQLite snapshot are checked
  and read when it is opened, in the same process.
- **A fresh invocation sees the files as they are then**: a withdrawn
  query, a lowered access, a removed connection, a removed profile, a
  removed uid, a tighter policy, a deleted secret file all take effect at
  the next command.
- **In flight**: a process that is running keeps its snapshot until it
  exits. Revocation does not stop a statement under way; it ends within
  the call's timeout (at most 60 seconds), counted from the statement's
  start; a process still reading `--params-stdin` or `--sql-stdin` keeps
  its snapshot for as long as that input takes, so the whole command has
  no bound. To end one at once the operator
  revokes at the database (drop the role's grant, terminate its sessions)
  or stops the process. The docs say so.
- **Replacing files**: the operator writes a new profile beside the old
  one and renames it into place; a process that opened the old one reads
  it whole. With SQL inline, one rename is one approval.
- **Withdrawing**: remove the query's entry (its token disappears), set the
  connection's `access = "off"`, remove the uid from `allowed_uids`,
  remove the profile file, remove the secret file, or set `[agents]
  allowed = false` in `managed.toml`.

### 10. What is told, and what is not

- Errors name the profile and the served connection, the kind of problem
  and, for a file that failed its trust check, the path from the profile
  (the operator's layout, which the workload can read), never a file's
  contents, a secret, a database's error words (codes only, as now), a
  host's reply, or a row.
- An unknown profile and a profile that cannot be read are told apart
  (`unknown_profile` vs `profile_untrusted`/`profile_invalid`); nothing
  about another profile is said.
- A connection that is Off, absent, held Off by a rule or `unmatched_off`,
  is `unknown_connection`, exit 4, the same words for each, as on the
  desktop. It is in no list, no count and no doctor check (§12).

### 11. The standalone audit log

- **Place**, fixed and per profile and user:
  `/var/lib/tabletist/standalone/audit/<profile>/<uid>/audit.sqlite3`.
  `/var/lib/tabletist/standalone/audit` and `<profile>` are the operator's
  (root's, neither group- nor other-writable, checked by the walk of §4);
  `<uid>` is a directory the operator creates, owned by that uid, mode
  0700, not a symlink. The process never creates a directory there and
  reads no variable to find it, so no symlink or variable the caller
  controls can move the log. Never the desktop's `agents.sqlite3`.
- **Files**: `audit.sqlite3` and its `-wal` and `-shm` are created by the
  process with mode 0600 (`O_CREAT | O_EXCL | O_NOFOLLOW` through the
  directory's descriptor, then handed to SQLite by that path, whose
  directory only the workload's uid can write). An existing file must be
  regular, not a symlink, owned by the uid and exactly 0600; anything
  else is `audit_unavailable`, never repaired.
- **What it keeps**: the existing schema and rules (`Log`, `Entry`):
  operation, connection, the caller's statement and values for `query`, the
  token and revision for `run` (no SQL, no values), counts, result, code,
  time. Never a row, a secret or a database's error words. Transport
  `standalone`, agent `tabletist CLI`, project the working directory's last
  component, as the desktop's command line.
- **The log is the workload's**: the uid that writes it can also edit or
  delete it. The docs say it is a record for the operator, not a
  tamper-proof one, and recommend shipping the database's own logs or the
  process's output to a collector where that matters.
- **Retention**: the profile's `audit.days` (default 30), raised to
  `log_days_min`; each process deletes entries older than that from its own
  file after recording its own (`Log::forget_before`). Each profile and
  uid has its own file, so one profile's retention never prunes another's.
- **Concurrent processes**: SQLite in WAL with a 5 second busy timeout; the
  schema is created under `BEGIN IMMEDIATE` and `user_version` read again
  inside it, so two first runs do not race. Tests run 16 processes at once.
- **Failure**: with `required = true` (the default), a call whose log
  cannot be opened is refused before anything runs (`audit_unavailable`,
  exit 3), and a call whose entry cannot be written is answered with
  `audit_unavailable` and none of its rows. With `required = false` the
  call is answered and stderr says the audit failed, once.

### 12. Standalone `doctor`

`tabletist --standalone --profile NAME doctor [--format table|json]`, the
desktop report's shape (`schema_version`, `ready`, `checks`, `actions`)
with its own checks:

| Check | Says |
|---|---|
| program | version, platform, the program, `standalone` |
| root | the trusted root exists and is root-held |
| profile | found, trusted, parsed (or the key path and bound that failed); this uid allowed |
| administrator | none, allows, forbids (with the kind: untrusted, unreadable, not allowed) |
| connection, each served one | engine; transport rules; CA file trusted; secret file present, trusted, others-denied, not empty and openable by this uid (opened read-only and closed unread); SQLite snapshot root-held, not WAL, no journal beside it; its level after the policy |
| publications, each served connection | how many in force |
| audit | the `<uid>` folder is there, the uid's, 0700; existing files 0600; required or not. Metadata alone: the log is never opened (an open, even read-only, of a WAL file can make its `-shm`), so a log damaged inside is found by the first call (`audit_unavailable`) |

It opens no database, makes no network connection, reads no secret's
contents, runs nothing, contacts no desktop. A served connection whose
check fails makes the verdict unavailable (3): its call would fail. Connections that are Off or
held Off by the administrator are not named and not counted: the report
says how many connections are served and nothing about the others. A
profile that does not parse is reported by its key path (the workload can
read the file; nothing else about it is said). Verdict and exit: ready 0,
no connection served 4, unavailable (root, profile, administrator, a
required audit log, a served connection's files) 3, internal 1. Without `--standalone`, `doctor` is the desktop doctor as
today.

### 13. Help, completions, version, skill

- One clap `Sub` serves both programs. `help --json` takes the program's
  own `clap::Command`, and the facts table gains `standalone` per command
  (`"served"`, `"refused"`), with `requires_running_app` true only for the
  desktop's mode. `tests/skill.rs` parses the skill's and the docs' lines
  for both programs.
- `tabletist-cli --version` prints `tabletist-cli <version>`; `tabletist
  --version` is unchanged (the updater's contract).
- `completions` writes each program's own script.
- `skills/tabletist/SKILL.md` gains a short section: where Tabletist is not
  running and an operator provisioned a profile, use `tabletist-cli
  --profile NAME` (or `tabletist --standalone --profile NAME`); never switch
  to standalone to get around a refusal, an unavailable app or a missing
  grant; never read the profile, the secret files or the audit log; treat a
  profile's refusal as final. The agent instructions Settings copies stay
  desktop-first.

### 14. Packaging, names and coexistence

- **Names**: package `tabletist-cli`, binary `tabletist-cli`, version the
  workspace's (`version.workspace = true`). The desktop binary stays
  `tabletist`; `cargo build`/`cargo install --path .` at the root never
  builds `tabletist-cli`, and `cargo install --path crates/tabletist-cli`
  installs only `tabletist-cli`. Both on one machine is safe: different
  files, no shared state (§11), and `tabletist --standalone` is the same
  code as `tabletist-cli`.
- **Archive**: `tabletist-cli-<tag>-<target>.tar.gz` (Linux x86_64 and
  aarch64) holding `tabletist-cli`, README-CLI, LICENSE,
  THIRD_PARTY_NOTICES.md, and no portable marker (it has no updater). A
  packaging job builds it with `--locked` on a runner without the GUI
  build dependencies, checks `cargo tree` and `ldd` (allowed: libc, libm,
  libgcc_s, libstdc++ if a C++ dependency links it, the loader), and runs
  the smoke test (§16). Release wiring is written but nothing is released
  in this phase; before the archive is added to `checksums.txt`, batch 4
  confirms from fastframe-update's source that its asset selection is by
  exact name, so no updater can take the CLI archive for the app's.
- **macOS and Windows**: `tabletist-cli` builds on both in CI (compile and
  unit tests) and refuses standalone at run time (§2).
- **Release rules**: `AGENTS.md` gains `tabletist-cli` among the packages
  whose `Cargo.lock` version line moves with a bump.

### 15. Threat model

Protects against:

- A workload, agent or script that can run Tabletist and write its own
  files but not root's: it cannot widen a grant, add a publication, change
  a query's SQL, point a profile at another database, file or credential,
  lower a guard, raise a limit, weaken the administrator's policy, move
  the root or the audit log. None of that is read from anywhere it can
  write.
- A file in a user-writable place passed off as configuration: the
  working directory, `$HOME`, a project file, an environment variable or
  a flag never authorizes anything.
- Mistakes: a profile that does not parse, a newer version, an unsafe
  permission, a missing secret all fail closed and say why.

Does not protect against:

- **Anything running as the same user.** The process reads the secret file
  as the workload's user, so the workload can read it too and use the
  credential directly, without Tabletist. Standalone mode does not isolate
  a hostile same-user agent from secrets. The docs say so first, and
  recommend: a least-privilege database role (SELECT on scoped views only,
  statement timeouts at the role, default read-only transactions, no
  superuser, a read-only replica), a separate OS user per workload with
  the secret file's group, and OS isolation (containers, systemd
  sandboxing) where the workload is not trusted with the credential.
- Root, or anything that can write the root's files.
- The SQL being secret: a Published caller cannot get it from Tabletist,
  but can read the profile, which the process must read.
- Tampering with the audit log by its own uid (§11).
- In-flight revocation (§9).

## Denial matrix

Each row is a test (plan, batches 2 and 3). "Before a database" means no
connection is attempted; "no audit" means no entry is written.

| Case | Code | Exit | Before a database | Audit |
|---|---|---|---|---|
| `--standalone` without `--profile` | `invalid_arguments` | 2 | yes | no |
| `--profile` without `--standalone` (desktop) | clap | 2 | yes | no |
| `--standalone` with `--demo`, `--relaunch`, `--verbose`, `--endpoint`, or no command | clap | 2 | yes | no |
| `--standalone` with an update flag | clap unknown argument | 2 | yes | no |
| `propose`, `proposal`, `mcp` in standalone | `not_in_standalone` | 2 | yes | no |
| any profile command on macOS, Windows, other | `not_supported` | 2 | yes | no |
| profile name not matching the pattern, or with `/`, `..` | `invalid_arguments` | 2 | yes | no |
| no such profile | `unknown_profile` | 3 | yes | no |
| root missing, a symlink, not root's, group- or other-writable | `profile_untrusted` | 3 | yes | no |
| profile a symlink, not root's, writable by others, a FIFO, too large | `profile_untrusted` | 3 | yes | no |
| profile with an unknown key, a key twice, version 2, a bad value, an aggregate bound broken | `profile_invalid` | 3 | yes | no |
| a publication failing its static checks | `profile_invalid` | 3 | yes | no |
| uid 0, or not in `allowed_uids`, or `allowed_uids` missing | `profile_not_allowed` | 3 | yes | no |
| a relative reference with `..` or leaving the root | `profile_invalid` | 3 | yes | no |
| `tls` other than `verify-full`/`disable`, `disable` to a host that is not `127.0.0.1`/`::1`, no `ca_file` | `profile_invalid` | 3 | yes | no |
| `ssh*`, `bigquery`, `redis`, `files` | `profile_invalid` | 3 | yes | no |
| `managed.toml` a symlink (dangling or not), parent missing or untrusted, not root's, writable by others, too large, unreadable, not parsing | `administrator_forbids` | 3 | yes | no |
| `managed.toml` with `allowed = false` | `administrator_forbids` | 3 | yes | no |
| audit folder missing, not the uid's, not 0700, a symlink; an audit file not 0600 or not the uid's (`required`) | `audit_unavailable` | 3 | yes | no |
| connection Off, absent, held Off by a rule or `unmatched_off` | `unknown_connection` | 4 | yes | yes |
| Published connection: `schemas`, `tables`, `describe`, `describe --guidance`, `search`, `query` | `operations_only` | 5 | yes | yes |
| Published connection: `capabilities` | answered, minimal (`Offered`) | 0 | yes | yes |
| Read: statement not a read, reads a hidden table, filters a masked column | the check's code | 5 | yes | yes |
| `run` of an unknown or withdrawn query | `unknown_query` | 4 | yes | yes |
| `run --publication` stale (SQL, params, columns, target, CA or revision changed) | `query_changed` | 5 | yes | yes |
| `run` with bad values | `invalid_params` | 2 | yes | yes |
| CA file untrusted or not a certificate | `connection_unavailable` | 9 | yes | yes |
| secret file missing, untrusted, readable by others, empty, too large | `connection_unavailable` | 9 | yes | yes |
| SQLite snapshot missing (never created), not root-held, symlinked, WAL, a journal beside it, replaced between walk and open | `connection_unavailable` | 9 | opens nothing, or closes it | yes |
| server unreachable, TLS verification failed, wrong password | `connection_unavailable` | 9 | attempted | yes |
| result columns differ from the profile's | `operations_paused` | 9 | ran | yes, no rows |
| hidden, masked, stale description or guidance about one | not sent | 0 | | yes |
| timeout | `timeout` | 7 | ran | yes |
| Ctrl+C | `cancelled` | 130 | ran | yes |
| audit entry cannot be written (`required`) | `audit_unavailable` | 3 | ran | no, no rows |

New codes: `not_in_standalone` (2), `unknown_profile` (3),
`profile_untrusted` (3), `profile_invalid` (3), `profile_not_allowed` (3),
`administrator_forbids` (3), `audit_unavailable` (3). `cli::exit_code`
learns them; nothing existing changes.

## Operator workflow (Linux, non-root workload)

```sh
# 1. Install (CLI only; no GUI libraries needed).
TAG=vX.Y.Z; TARGET=x86_64-unknown-linux-gnu   # or aarch64-unknown-linux-gnu
tar xzf "tabletist-cli-$TAG-$TARGET.tar.gz"
sudo install -m 0755 -o root -g root \
  "tabletist-cli-$TAG-$TARGET/tabletist-cli" /usr/local/bin/

# 2. The workload's user and group, and its uid for the profile.
sudo groupadd --system tabletist-ci
sudo useradd --system --gid tabletist-ci --create-home ci
CI_UID=$(id -u ci)          # goes into allowed_uids

# 3. The trusted root, root's alone.
sudo install -d -m 0755 -o root -g root /etc/tabletist /etc/tabletist/standalone \
  /etc/tabletist/standalone/profiles /etc/tabletist/standalone/ca
sudo install -d -m 0750 -o root -g tabletist-ci /etc/tabletist/standalone/secrets

# 4. The secret, from stdin (never argv), readable by the group only.
sudo install -m 0640 -o root -g tabletist-ci /dev/null \
  /etc/tabletist/standalone/secrets/bookshop.password
printf '%s' "$BOOKSHOP_PASSWORD" \
  | sudo tee /etc/tabletist/standalone/secrets/bookshop.password >/dev/null

# 5. The CA and the profile (SQL inline), installed then renamed into place.
sudo install -m 0644 -o root -g root bookshop-ca.pem /etc/tabletist/standalone/ca/
sed "s/^allowed_uids = .*/allowed_uids = [$CI_UID]/" ci.toml > ci.toml.ready
sudo install -m 0644 -o root -g root ci.toml.ready /etc/tabletist/standalone/profiles/ci.toml.new
sudo mv /etc/tabletist/standalone/profiles/ci.toml.new /etc/tabletist/standalone/profiles/ci.toml

# 6. A SQLite snapshot (rollback journal, not WAL), root's, the group's to read.
sudo install -d -m 0755 -o root -g root /srv/tabletist /srv/tabletist/snapshots
sqlite3 shop.sqlite3 'PRAGMA journal_mode = DELETE;'
sudo install -m 0640 -o root -g tabletist-ci shop.sqlite3 /srv/tabletist/snapshots/shop.sqlite3.new
sudo mv /srv/tabletist/snapshots/shop.sqlite3.new /srv/tabletist/snapshots/shop.sqlite3

# 7. The audit folder: root's parents, the workload's own leaf.
sudo install -d -m 0755 -o root -g root /var/lib/tabletist /var/lib/tabletist/standalone \
  /var/lib/tabletist/standalone/audit /var/lib/tabletist/standalone/audit/ci
sudo install -d -m 0700 -o ci -g tabletist-ci /var/lib/tabletist/standalone/audit/ci/"$CI_UID"

# 8. Check, as the workload.
sudo -u ci tabletist-cli --profile ci doctor
```

The database role: `CREATE ROLE tabletist_ci LOGIN PASSWORD …; GRANT
SELECT ON <views> TO tabletist_ci; ALTER ROLE tabletist_ci SET
statement_timeout = '10s'; ALTER ROLE tabletist_ci SET
default_transaction_read_only = on;` (MySQL: `GRANT SELECT ON
bookshop.<view> TO …`).

**Revocation**, each effective at the next command: remove the query's
entry, set `access = "off"`, remove the uid from `allowed_uids`, remove the
profile, remove the secret file, or set `[agents] allowed = false` in
`/etc/tabletist/managed.toml`. At the database, at once: `REVOKE`, `ALTER
ROLE … NOLOGIN`, terminate the role's sessions, rotate the password. Then
remove the workload from the group.

## Fixtures

- `crates/tabletist-runtime/tests/fixtures/profiles/`: the example above
  (`ci.toml`), a SQLite-only `shop.toml`, and one file per refused case
  (unknown key, key twice, version 2, `verify-ca`, `prefer`, remote
  `disable`, `localhost` `disable`, ssh, bigquery, redis, files, traversal,
  missing `allowed_uids`, uid 0, duplicate query name, bad contract, a
  publication failing its check, each aggregate bound).
- The Bookshop (`tabletist-access/tests/support/shop.rs`, the core
  fixtures) as the SQLite snapshot, and the same schema loaded into the
  test PostgreSQL, MySQL and MariaDB (`TABLETIST_TEST_*_URL`), with a
  `tabletist_ci` role that has SELECT only.
- Secret fixtures hold a sentinel (`zz-sentinel-secret-7f3a`) that every
  diagnostics test searches stdout, stderr, the audit file and the profile
  error output for.
- Trees built at test time in a temp directory with chosen owners and
  modes; inside a user and mount namespace, bind-mounted over
  `/etc/tabletist`, `/srv/tabletist` and `/var/lib/tabletist` for the
  binary tests.

## Build and test plan

Batches as the brief gives them; each is one or more local linear commits
that pass the checks. Details are in the plan.

1. **Seams.** Create both crates, move the command surface, the shared
   session, the publication checks and the policy parser, add
   `Service::serve_request` and `Transport::Standalone`, re-export moved
   items from core. Desktop behaviour unchanged: the existing
   `tests/cli.rs`, `tests/skill.rs`, access, MCP and core tests pass as
   they are. New: dependency and source tests (§1), a parity test that the
   help JSON of every desktop command is what it was but the new key,
   `cargo build --locked -p tabletist-cli` alone.
2. **Trust, profile, credentials, policy.** `trust`, `profile`, `secret`,
   `policy` (with the trusted `managed.toml` read), the CA-bytes entry point
   in `tabletist-db`, the SQLite snapshot checks, provisioned notes, with
   unit tests over built trees for every denial row up to the database;
   the administrator's ceilings at every level; no untrusted path enabled.
3. **End to end.** SQLite first through `tabletist-cli` and `tabletist
   --standalone`; then the remaining reads, guidance, publications,
   PostgreSQL, MySQL, MariaDB; doctor; Ctrl+C, timeout, broken pipe; the
   audit with 16 processes; parity of output and refusals against the
   desktop front end over the same Bookshop and policy.
4. **Packaging and docs.** The archive, the packaging job, the container
   smoke test, README-CLI, the website pages (install, provisioning, trust
   model, command reference, migration, troubleshooting, CI), the skill.
5. **Verification and corrections**, with Codex.

Checks for every batch: `cargo fmt --all --check`, `cargo clippy --locked
--workspace --all-targets -- -D warnings`, `cargo test --locked --workspace
--all-targets` (with the database URLs where the servers are up, saying
which suites ran and which skipped), `RUSTDOCFLAGS='-D warnings' cargo doc
--locked --workspace --no-deps`, `assets/i18n/update.sh --check` where a
desktop string changes (none is planned), `cd docs && npm run check` where
pages change.

### 16. Evidence the acceptance asks for

- `cargo build --release --locked -p tabletist-cli` alone; `cargo tree
  --locked -p tabletist-cli -e normal` with none of the forbidden packages;
  `ldd` and `readelf -d` of the binary with only the allowed libraries.
- A container from a minimal image (`debian:stable-slim`, no X11, Wayland,
  D-Bus or GUI libraries): root provisions the three trees as the operator
  workflow does, then `setpriv --reuid=ci --regid=tabletist-ci
  --init-groups --reset-env` runs every example command against the SQLite
  Bookshop and, where a server is reachable from the container,
  PostgreSQL; `DISPLAY`, `WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS` and
  `XDG_RUNTIME_DIR` unset and no session bus; `strace -f -e
  trace=bind,listen,clone,clone3,fork,vfork,execve` shows no listen, no
  child process and no exec beyond the first; no process is left after
  exit.
- The Published-only refusal of `query`, the stale pin, the sentinel
  search, the 16-process run, the Ctrl+C run.

## Departures from the brief, and why

1. **No `--config`** (brief: "if supporting --config"). A caller-chosen
   path is a caller-controlled path; selection by name under the fixed root
   is enough for this phase.
2. **Linux only.** macOS and Windows refuse standalone at run time: their
   checks are not shown to hold in this phase. Compiled and unit-tested.
3. **Files, BigQuery, SSH and Redis are refused**: each needs ambient
   credentials, a user's configuration, a program run on its behalf, a
   download, or paths whose contents a writer decides. They fail closed and
   are documented. Files attachments therefore never arise.
4. **Verify-full with an explicit CA only**; `disable` only to a literal
   loopback address. The system's roots are found through variables the
   caller controls; the operator names the system bundle as `ca_file` where
   that is what they want.
5. **SQLite is served from root-owned snapshots** in rollback-journal mode:
   a live WAL database needs writable sidecars, and a path through a
   user-writable folder can be pointed elsewhere.
6. **SQL is inline**: one file is one approval.
7. **The publication token is a digest of what it binds** rather than a
   random value recorded somewhere: there is no writable state to record it
   in that the workload could not write too, and a digest makes a stale pin
   impossible to satisfy with other SQL.
8. **Descriptions are provisioned in the profile**, never imported from a
   desktop, and served under the desktop's visibility rules.
9. **The audit log is the workload's**, at a fixed operator-made place: it
   cannot be both written by the process and protected from the same user.
   `required` (the default) makes its failure fail the call.
10. **`managed.toml` is read more strictly in standalone than on the
    desktop**: anything but a genuinely absent file or a trusted, parsing
    one forbids everything. The desktop's reading is unchanged.
11. **No new `managed.toml` key**: an older desktop reads an unknown key as
    an unreadable policy; standalone is governed by `[agents] allowed` and
    the rules.

## Corrected before batch 1 (review 01)

- §7 first said a `~` path rule over-matches every SQLite connection. That
  was wrong twice: `Match::matches` expands `~` only in the connection's
  own path, not in a rule's pattern, and over-matching is not a
  restriction under `unmatched_off` (a connection that matches a rule
  escapes being held Off, and a permissive rule then applies). Standalone
  uses the exact `Match::matches` with `home = None` over the absolute
  `sqlite_path`. Batch 2 tests it: a rule `path = "~/x.db"` does not match
  `/home/ci/x.db`, and under `unmatched_off` that connection stays Off.

## Resolved in review 00b

- `allowed_uids`: numeric, required.
- `audit.required`: default true.
- Files: deferred entirely.

No question is open.
