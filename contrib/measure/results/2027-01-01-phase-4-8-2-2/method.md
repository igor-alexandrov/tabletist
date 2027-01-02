# Reproducing the DuckDB findings

Commit `9845b7cc`, which has #551 and #552. rustc 1.98.0, the release profile
and the lock file as they are. The machine is the one of the
[January 1 audit](../2027-01-01-phase-4-8-1/method.md); the exact host,
commits, trees, toolchain and SHA-256 of every program, tool and fixture are
in the raw files. The audit's 142.53 ms for discovery was of `4c01db47`, and
is a reference here, not a baseline.

## What was compared

- **A/A.** `parent` and `candidate` were one and the same pair of files. It
  shows the noise of the method. There is no candidate build in these results.
- **Diagnosis.** An instrumented `tabletist-cli`, built from an exported copy
  of the commit and [a patch](../../duckdb_phase.patch). Its times explain
  shares; they are not mixed with the A/A times. Spans overlap: "DuckDB open,
  all" holds the steps of the open.
- **Catalog.** [A probe](../../duckdb_catalog.rs) that reads a snapshot's
  catalog in five ways, each in a fresh engine with the snapshot's settings.
  Its times are estimates for a diagnosis. Each cell is written as `Debug`
  text inside the clock, which the product does not do. "No views" does not
  list the views, which the product would still have to find.

The small fixture is the audit's six tables. The large one adds 200 tables of
20 columns in four schemas, 20 views and 10 tables with a generated column.
SQLite is the control. Discovery is six fresh processes (connections,
capabilities, schemas, tables, two descriptions); investigation is search,
describe, a lookup, a grouped join and a page.

Everything is warm. An A/A block runs both roles, A B and then B A in the next,
with one warm-up and four counted rounds a role, from fresh copies on tmpfs.
Each timed block holds the performance lock alone from its copies to its last
answer, needs three calm seconds first, and is rejected by the audit's rules
(a compiler, more than 6 busy CPUs in over 10% of the
readings, memory pressure, pages back from swap). The lock is
let go while it waits for quiet.

Every answer is held to what the fixtures say it has to be: exit, members,
types, rows, or the refusal's code. Two roles that fail alike do not pass.

## Commands

In bash, from the root of a checkout of `9845b7cc` that has these tools.
`TMPDIR` has to be a folder on a tmpfs that may run programs: each block's
copies go there. What is not timed shares the performance lock. The timed
commands take it alone by themselves: never run those under `flock`.

```sh
set -eu
export CARGO_TARGET_DIR=$PWD/target TMPDIR=$(mktemp -d /tmp/duckdb-phase.XXXXXX)
[ "$(stat -f -c %T "$TMPDIR")" = tmpfs ]
LOCK=/tmp/tabletist-parallel-$(id -u)-performance.lock; touch "$LOCK"
shared() { flock -s "$LOCK" "$@"; }
W=$PWD/target/phase4822; M=contrib/measure; D=$W/diagnostic; E=$W/build/release/examples
PARENT=$TMPDIR/parent
mkdir -p "$W/source" "$D" "$PARENT"

# The clean parent: each program by itself, in the audit's order.
for program in tabletist tabletist-cli; do
  shared cargo build -j16 --locked --release --target-dir "$CARGO_TARGET_DIR" -p $program --bin $program
  install -m555 "$CARGO_TARGET_DIR/release/$program" "$PARENT/"
done

# What a role's folder says of itself.
manifest() {
  (cd "$1" && sha256sum $2 > hashes)
  git rev-parse '9845b7cc^{commit}' > "$1/rev"
  (rustc -vV; sha256sum Cargo.lock) > "$1/toolchain"
}
manifest "$PARENT" "tabletist tabletist-cli"

# The diagnostic program and the probes, from an exported copy.
git archive 9845b7cc | tar -x -C "$W/source"
patch -p1 -d "$W/source" < $M/duckdb_phase.patch
mkdir -p "$W/source/crates/tabletist-db/examples"
cp $M/duckdb_catalog.rs "$W/source/crates/tabletist-db/examples/phase_catalog.rs"
build() { shared cargo build -j12 --locked --release --target-dir "$W/build" --manifest-path "$W/source/Cargo.toml" "$@"; }
build -p tabletist-cli --bin tabletist-cli
build -p tabletist-db --example phase_fixture --example phase_catalog
cp "$W/build/release/tabletist-cli" "$E/phase_fixture" "$D/"
cp $M/duckdb_phase.patch "$D/diagnostic.patch"
manifest "$D" "tabletist-cli phase_fixture"

# Not timed.
shared python3 -B -m unittest discover $M
shared python3 -B $M/duckdb_phase.py prepare --writer "$E/phase_fixture"
shared python3 -B $M/duckdb_phase.py parity --parent "$PARENT" --candidate "$PARENT" --out "$W/parity.json"
shared python3 -B $M/duckdb_catalog.py check --probe "$E/phase_catalog" --writer "$E/phase_fixture" --out "$W/check.json"

# Timed, one after another.
python3 -B $M/duckdb_phase.py run --parent "$PARENT" --candidate "$PARENT" --out "$W/noise"
python3 -B $M/duckdb_phase.py diagnose --program "$D" --out "$W/diagnosis.json"
python3 -B $M/duckdb_catalog.py time --probe "$E/phase_catalog" --out "$W/catalog.json"
python3 -B $M/duckdb_phase.py report "$W/noise"
```

The programs measured here were built so. The diagnostic build began from a
clone of the parent's build folder, so as not to compile DuckDB again.

The patch applies with `git apply` too. The diagnosis records its SHA-256 as
`cb830007…`. The file here is `9b83aa10…`: its blank context lines have since
lost their one space, and nothing else changed. `sed 's/^$/ /'` gives the
recorded one again, and both make the same tree.

## Raw data

Gzip without a time stamp, JSON with sorted keys.

- [aa.json.gz](aa.json.gz): the campaign and its blocks, by file name. Written
  out to a folder, `duckdb_phase.py report` reads them, and gives the same rows
  in another order.
- [diagnosis.json.gz](diagnosis.json.gz): every command's spans in
  nanoseconds, and the contract check's outcome by answer.
- [catalog.json.gz](catalog.json.gz): `comparison` and `check` of
  `duckdb_catalog.py`, and `independent`, the reviewer's repeat.

The repeat used the same probe, and a driver of its own over the same lock and
quiet rule: three ways, their order turned each round, one warm-up and 18
counted engines a way and fixture. Its rows are fixture, way and the sum of the
steps in ms.
