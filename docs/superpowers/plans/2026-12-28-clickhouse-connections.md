# ClickHouse connections (Phase 5.2.2)

**Goal:** a person can save, test and open a ClickHouse connection. It shows
that the server answers, its version and its time zone, and nothing more: no
catalog, no SQL, no restored tabs, no access for programs.

**Spec:** `docs/superpowers/specs/2026-10-31-clickhouse-read-only-engine-design.md`.
Its "Current state" holds over the rest of that file. This plan holds over it
for 5.2.2.

**Not here:** the catalog (5.2.3), SQL and grids (5.2.4), the command line and
`tabletist-access` (5.2.5), standalone mode (5.2.6).

## Status (2026-12-28)

Steps 1 to 3 are built on the branch `phase5-2-2-clickhouse-connections`.
Where the code differs from the text below, this section holds.

| Step | State |
| --- | --- |
| 1, registration | Built |
| 2, opening one | Built |
| 3, saving and showing one | Built, but for the canvas (below) |

- **`prefer`:** never a URL's or the file's default, as decided. The
  dialog's new connection does start with it, as every server's does.
- **URLs:** `sslmode` and `sslrootcert`, each in the spellings the other
  servers take, are the only parameters. `secure`, `ssl`, `user`,
  `password` and `database` in the query are refused, not read.
- **`http://` and `https://`** read as ClickHouse in the dialog's URL field
  only. A copied web address is never taken for one.
- **Passwords go with their way:** the host, port, user, TLS mode, CA file
  and tunnel. A change drops the keyring's, and refuses the saved command
  until it is entered again.
- **Kept tables and editors** stay stored through a launch, a relaunch
  after an update and a close, and come back with a type that has them.

**Not done:** the page and the dialog are not on the design canvas, though
step 3 asks for that first. The ru and pt-BR messages have had no native
reader.

### Running the integration tests

```bash
docker compose up -d --build --wait clickhouse ssh
export TABLETIST_TEST_CLICKHOUSE_URL=http://tabletist:tabletist@localhost:58123/tabletist
export TABLETIST_TEST_CLICKHOUSE_HTTPS_URL=https://tabletist:tabletist@localhost:58443/tabletist
export TABLETIST_TEST_SSH_URL=ssh://tabletist:tabletist@localhost:52222
cargo test -p tabletist-db --lib clickhouse
cargo test -p tabletist-db --test clickhouse
cargo test -p tabletist-core --lib a_clickhouse_session_opens
cargo test -p tabletist --lib a_real_server
```

- A test without its URL says "skipped" and passes: read the output.
- The test that makes users does so only on the compose file's own server,
  at exactly these URLs, and drops them again.
- The window's tests keep their files in a temporary folder and their
  passwords in a keyring in memory.
- CI's ClickHouse step runs the first three. It does not build the desktop
  crate's tests, so the window's run by hand.

## Decisions

| Question | Decision |
| --- | --- |
| Identity | `Driver::ClickHouse` and `Dialect::ClickHouse`, and `Driver::dialect()` gives the one for the other |
| Can it run SQL? | A question of its own, never read from the identity. `Dialect::executable()` says no for ClickHouse, and `Driver::sql_dialect()` gives a dialect only where statements run |
| Programs | `Driver::agent_support()` is `None`. `Dialect::agent_support()` grants nothing, with `Execution::Unavailable` |
| Writes | `Driver::writes()` is false for BigQuery, Redis and ClickHouse. Files can write |
| `clickhouse://host` | Plain HTTP on 8123 |
| TLS `prefer` | Only when named (`sslmode=prefer`, or chosen in the dialog) |
| `https://host` | `verify-full` on 8443 |
| Many servers behind one address | Not supported: a connection needs one server |

`prefer` is not the default because a TLS hello sent to the plain HTTP port can
read as an unfinished request, and the server then waits longer than the
handshake may take (`compose/clickhouse/README.md`). A timeout never falls back
to plain HTTP.

## Step 1: registration

Everything in one change, since a variant compiles only once every match has
answered.

- The two variants, `label`, `default_port` (8123), `tls_port` (8443; the
  default port for the other servers), serde name `clickhouse`.
- Every `match` names ClickHouse. No `_` arm, `==` or `matches!`.
- Opening one is refused before a tunnel, a password or a socket is used.
- `connections.toml` refuses `driver = "clickhouse"` as not supported yet. As
  today, that refuses the file. Step 3 gives it a file version.
- Not in the dialog's types, and no URL reads as one.
- `App::has_sql` and the other gates ask `sql_dialect()`.
- The administrator's rules know the word `clickhouse` and match host, port and
  database. A saved ClickHouse connection is read-only whatever its box says.
- Agents, the service, published queries, proposals, attaching to a Files
  connection and standalone mode: none takes one.

Tests: the identity and serde round trip; `writes` and `tls_port` for every
driver; the dialect refuses every statement; no capability from the dialect;
opening is refused without a connection made; no `agentable` or `offering` with
access set to Read or Published; read-only with `read_only = false`; a policy
rule by driver.

## Step 2: opening one

In `tabletist-db`: a `Conn` over `clickhouse::Session` that is an `Adapter`.
What is not built answers `Error::Unsupported`.

- Connecting sends one fixed statement, with no text from a person in it. TCP
  and TLS alone do not check the password. It reads the version, the zone, the
  server's identity (`serverUUID()`) and whether the statement sees its own row
  in `system.processes`. One deadline covers the tunnel's end to its answer.
- **Self visibility:** without its own row, the connection is refused, and the
  message names `system.processes`.
- **Single server:** the identity is read on two connections held open
  together. Two answers refuse the connection. One answer is no proof, so
  nothing says "verified".
- **Stopping:** the count after a kill asks the same two things again. `0` is
  taken only when the count sees its own row and comes from the identity known
  since connecting. Else the statement stays unconfirmed, and the session runs
  nothing beside it.
- A user whose profile is `readonly=1` may be refused the URL's settings. The
  fixed statement is sent with none it can do without, and a refusal says why.
- URLs: `clickhouse://` and `https://` as above, `http://` as `disable` on
  8123. A port written in the URL is kept, `:443` and `:80` too, which the
  `url` crate drops. `secure`, `ssl`, `user`, `password` and `database` in the
  query are read or refused, never ignored, and never logged.
- `effective_tls`: `require` with a CA file is `verify-ca`, as for PostgreSQL.
- SSH as for the other servers; TLS checks the real host's name.
- A password that cannot be a header (CR, LF) is `InvalidSpec`.

## Step 3: saving and showing one

- `connections.toml` version 16. First give the Redis keys their own constant,
  15: `VERSION` stands for them in two places, and a bump alone would refuse
  version 15 files that have them.
- `[connections.agents]` is refused for ClickHouse, and changing a connection
  to ClickHouse drops its agents' settings, so nothing turns on by itself in
  5.2.5.
- Passwords from the keyring, asked for, or from a command, as for PostgreSQL
  and MySQL. The dialog warns where a password can be read on the way.
- The dialog's type, with the port following TLS while it holds the other
  default. The read-only box is on and fixed.
- A status page of its own, drawn on the design canvas in both looks first: the
  server, version, zone, TLS, when it was checked, and Check again.
- `after_connect` asks for no tree. `Workspace::opened` does not wait for one.
  The view and `keys.rs` branch on the driver.
- Kept tables and editors are not put back in a ClickHouse window. The editors'
  text stays stored.
- Opened at launch, after an update and after an idle close as other
  connections are; the page offers Reconnect.

## Checks

Against compose, over HTTP, HTTPS and SSH:

- a wrong password, an unknown database, and a server that accepts and stays
  silent (the deadline);
- a user that may not read `system.processes`, one whose row policy hides its
  rows, and one with a `readonly=1` profile;
- `prefer` on both ports, `require`, `verify-ca` and `verify-full`, with a
  wrong CA and a wrong name.

With a fake server: two identities at connect; a count of `0` from another
identity, or without its own row, is not taken; no statement follows it.

In the app: a retyped connection restores nothing; launch, wake and reconnect;
a real version 15 file with Redis keys still opens.

To find out on 25.8 before step 2 relies on it: what `serverUUID()`,
`queryID()` and `system.processes` need of a minimal user, and which settings a
`readonly=1` profile refuses.

## What 5.2.3 takes from this

The adapter's catalog methods are there and answer `Unsupported`, so the
catalog fills them in. It replaces the status page with the tree.
`executable()` stays false until 5.2.4 has the allowlist, and `agent_support()`
stays `None` until 5.2.5 has the checks.
