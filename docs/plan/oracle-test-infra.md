# Oracle support: test infrastructure

Companion to [oracle-support.md](oracle-support.md).

## The image

`gvenzl/oracle-free` (Oracle Database 23ai / "26ai" Free, packaged by
Gerald Venzl, an Oracle employee; the images Oracle's own driver projects
test with: rust-oracledb's benchmark used `gvenzl/oracle-free:23-slim`).
**[V]** <https://github.com/MuhDur/rust-oracledb/blob/main/docs/PERFORMANCE.md>

| Tag | amd64 compressed | arm64 compressed | Notes |
| --- | --- | --- | --- |
| `slim` | 814 MB | 682 MB | smallest; fewer options (no Java, no Text, ...) |
| `slim-faststart` | 1.24 GB | 1.13 GB | database already expanded in the image: faster start |
| `latest` | 1.11 GB | 961 MB | "recommended for most use cases" |
| `latest-faststart` / `23-faststart` | 1.56 GB | 1.41 GB | |
| `full` | 2.09 GB | 1.87 GB | everything |

**[V]** <https://hub.docker.com/r/gvenzl/oracle-free/tags> (pushed about
2026-11-18).

- **Apple Silicon**: native arm64 images since 23.5; multi-arch tags pick
  the right one. **[V]**
  <https://www.geraldonit.com/oracle-database-free-for-arm-and-multi-platform-images-now-available/>
- **Licence**: Oracle Database Free is free to use, including for
  development and testing and (within its limits: 2 CPUs, 2 GB RAM, 12 GB
  user data) production, under the "Oracle Free Use Terms and Conditions".
  **[U]** (not re-read for this plan; the limits matter only for a
  heavier test). Pulling it in CI is what thousands of projects do.
- **Start-up**: the container is healthy only after the database is open;
  `healthcheck.sh` in the image reports it. Non-faststart images expand
  the data files on first start. Expect roughly 1 to 3 minutes with
  `slim` and under a minute with `slim-faststart` on a GitHub runner
  **[U]**: measure in phase 0 and pick the tag on the numbers.
- **What it does not test**: Oracle 19c and 21c (no Free image for them in
  this repository; `gvenzl/oracle-xe:21-slim` exists for 21c XE **[U]**),
  12c, NNE, RAC. 19c is the most common production version: test it at
  least by hand before release (open question: a 19c instance for the
  owner, e.g. a free Autonomous Database in Oracle Cloud, which is 19c or
  23ai and needs a wallet: that also tests mTLS).

## compose.yaml

Add, beside `postgres`, `mysql`, `mariadb` and `ssh` (ports follow the
`5xxxx` pattern, published on 127.0.0.1 only, public credentials):

```yaml
  # Oracle Database Free (23ai), for TABLETIST_TEST_ORACLE_URL. The app
  # user tabletist owns the Bookshop schema in the FREEPDB1 PDB.
  oracle:
    image: gvenzl/oracle-free:${ORACLE_TAG:-23-slim-faststart}
    environment:
      ORACLE_PASSWORD: tabletist-sys
      APP_USER: tabletist
      APP_USER_PASSWORD: tabletist
    ports:
      - "127.0.0.1:51521:1521"
    volumes:
      # Run once at first start, as the app user: a second schema with a
      # table, so schema listing has more than one, and the grants tests need.
      - ./compose/oracle-init:/container-entrypoint-initdb.d:ro
    healthcheck:
      test: ["CMD", "healthcheck.sh"]
      interval: 5s
      timeout: 5s
      retries: 60
```

Pin the tag to a digest-stable version tag in the end (for example
`23.26.1-slim-faststart` if published **[U]**), as `postgres:17` and
`mysql:8.4` are pinned to a major.

`compose/oracle-init/` (new): an `.sql` that creates a second user
(`billing`) with one table, grants `SELECT` on it to `tabletist`, and
grants `tabletist` `SELECT_CATALOG_ROLE` only in a separate user
(`tabletist_dba`) so both "DBMS_METADATA works" and "falls back to
catalog-built DDL" can be tested. The Bookshop fixture itself is written
by the tests, as the other engines' are (`crates/tabletist-db/src/fixtures.rs`).

## The test URL

Existing pattern (`AGENTS.md`, `compose.yaml` header, `ci.yml`):
`TABLETIST_TEST_PG_URL`, `TABLETIST_TEST_MYSQL_URL`, `TABLETIST_TEST_SSH_URL`.
Without the variable a test prints "skipped" and passes.

New: `TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1`

The `oracle://user:password@host:port/service` form is the same URL the
connection dialog accepts (phase 1 adds it to `spec.rs`'s URL parser), so
the tests parse it with the app's own code. Optional second variable for
the DDL-privileged user: `TABLETIST_TEST_ORACLE_DBA_URL`.

New test file `crates/tabletist-db/tests/oracle.rs`, with the same helper
shape as `tests/postgres.rs` and `tests/mysql.rs` (read the variable, else
print "skipped" and return). The cross-engine suites (`tests/agent.rs`,
`tests/ddl.rs`, `tests/insert_audit.rs`, `tests/lookup.rs`,
`tests/delete_rows.rs`, `tests/export.rs`) gain an Oracle arm the same way.

## CI job

Written: the `oracle` job in `.github/workflows/ci.yml`, on
`ubuntu-latest` only (a service container is not used: `docker compose up
-d --wait --wait-timeout 600 oracle` keeps one definition, the one in
`compose.yaml`, as the MySQL job does). Its steps:

1. `cargo tree --locked --workspace --target all --edges all --invert
   aws-lc-rs` (and `aws-lc-sys`): cargo exits with "did not match any
   packages" when the crate is absent, which is the pass; any other outcome
   fails the job. Checked locally against this branch: both absent.
2. Start the container and wait for its `healthcheck.sh`.
3. `cargo test --locked -p tabletist-db --lib --test oracle --test
   insert_audit --test lookup --test delete_rows --test agent --test ddl
   --test export` and `-p tabletist-core --lib backend::agents`, with
   `TABLETIST_TEST_ORACLE_URL` set. On failure the container's log is printed.

Timeout 90 minutes, as the other database jobs (a cold cache builds DuckDB).
The image (about 1.2 GB) is pulled every run and not cached: restoring a
saved tarball from the Actions cache is no faster than Docker Hub, and
anonymous pulls are rate limited per runner IP, so if a run fails on the
pull, re-run it (or switch the image to `ghcr.io/gvenzl/oracle-free`, which
the image's author also publishes **[U]**). CI also runs on pushes to
`oracle-support`, not only `main` and pull requests, so the fork gets runs
without opening a pull request. Not yet measured: the start-up time on a
runner. The `oracle` test file does not read the variable yet at this
commit; until it does, the job proves the build, the aws-lc check and the
container start only.

The macOS and Windows CI jobs build and run the unit tests only, as for the
other servers; nothing Oracle-specific runs there, but the crate compiles
there, which is the platform check for a pure-Rust driver.

## Local runs on Apple Silicon

```bash
docker compose up -d --wait oracle
TABLETIST_TEST_ORACLE_URL=oracle://tabletist:tabletist@localhost:51521/FREEPDB1 \
  cargo test -p tabletist-db --test oracle
```

Colima / Docker Desktop need at least 2 GB of memory for the container
(Oracle Free's own floor) **[U]**.

## Verified locally (2026-12-01)

Apple Silicon Mac, OrbStack docker (linux/arm64), run with the files in
this branch.

- **Tag used:** `gvenzl/oracle-free:23-slim-faststart` (digest
  `sha256:cebd977833411a42170777d8e9ccf616a028a2bb137ae96498354ab6c7510268`).
  It is a native arm64 image, no emulation. `ORACLE_TAG` in the
  environment picks another.
- **Size:** 1.22 GB content, 6.1 GB on disk (OrbStack's figure, expanded).
- **Start:** `docker compose up -d --wait oracle` on a fresh container
  (image already pulled) took 26 s to healthy, init scripts included.
- **URL:** `oracle://tabletist:tabletist@localhost:51521/FREEPDB1`.
  Passwords: `tabletist` (app user), `tabletist-sys` (SYS/SYSTEM),
  `billing`, `tabletist_dba`, `writer` (same as the user name).
- **Init scripts** (`compose/oracle-init/`, mounted at
  `/container-entrypoint-initdb.d`): `01-users.sql` (billing with
  `invoices` and a SELECT grant to tabletist, `tabletist_dba` with
  `SELECT_CATALOG_ROLE`, `writer` with only CREATE SESSION),
  `02-bookshop.sql` (the Bookshop: same 7 tables, 12 books, 40 order
  items, indexes, comments, views `recent_orders`, `customer_names`,
  `in_stock`), `03-extras.sql` (sequence `order_numbers`, identity table
  `price_changes`, synonym `books_syn`, materialized view
  `publisher_totals`, quoted tables `"MixedCase"` and `"Mixed Case"`,
  `all_types`, `nulls_and_empties`), `04-oracle-23.sql` (`flags_23` with
  BOOLEAN, 23ai only).

Gotchas:

- The init scripts run as SYS in the **root container (CDB$ROOT)**, not in
  the PDB: every script starts with `ALTER SESSION SET CONTAINER =
  FREEPDB1`. Without it, `tabletist` "does not exist" and the container
  exits with code 1 (so `--wait` fails with "exited (1)").
- A failing script stops the whole init and the container exits; check
  `docker logs`. Scripts run only on a container's first start; use
  `docker compose down -v` then `up` to rerun them. They are also safe to
  rerun by hand (drop blocks first).
- SYS cannot create a materialized view over another schema's tables
  (ORA-01031), so `03-extras.sql` reconnects as `tabletist` with
  `CONNECT` (inside the container, `localhost:1521`).
- A materialized view also shows up in `USER_TABLES` (its container
  table, here `PUBLISHER_TOTALS`): the driver must tell the two apart with
  `USER_MVIEWS`.
- `in_print` is `NUMBER(1)` (BOOLEAN needs 23ai; floor is 19c); only
  `flags_23` uses BOOLEAN.
- Empty strings are stored as NULL (`nulls_and_empties` row 3); a single
  space is not NULL (row 4).
- Only the port is published, on 127.0.0.1. The container keeps running
  for the other worktrees; the data lives in the container, not a volume.
- Not verified: the Docker memory floor (the OrbStack default was
  enough), and 19c behaviour (no 19c image here).
