# Reproducing the January 2 retention findings

[programs.json](programs.json) has the commits, lock files, executable
hashes, compiler, release profile, data hash, glibc and host. 0.11.2 is commit
90dd0ef3f379aac04d3316f1ae6bd7c2d10a55d7 and `HEAD` is main at
9845b7cc23f2b70ac06d09f2ed81cee2764eee1a. Both and the rejected candidate
were built with the same rustc and release profile. The manifest of the two
releases does not record their Cargo version.

## Commands

From the repository root, in a checkout without `target/phase481`. Everything
that builds, tests or measures on the machine uses the one lock. Builds and
tests share it:

```sh
LOCK="/tmp/tabletist-parallel-$(id -u)-performance.lock"
flock -s "$LOCK" python3 -B -c 'import sys; sys.path.insert(0,"contrib/measure"); import build_audit as b; b.REFS=("v0.11.2",); b.main()' 9845b7cc23f2b70ac06d09f2ed81cee2764eee1a
flock -s "$LOCK" python3 contrib/measure/audit.py prepare --ref v0.11.2
flock -s "$LOCK" python3 contrib/measure/audit.py prepare --ref HEAD
flock -s "$LOCK" python3 -m unittest discover contrib/measure
```

`build_audit.py` adds `HEAD`, the commit it is given, to its `REFS`, so the
override builds these two versions and not all four. The recorded manifest
holds those two. The first `prepare` makes the data. The second builds main's
seeder, for the audit's own commands.

One block of one phase is one command. It takes the lock alone, warm-up and
settling included, and never while it only waits for a quiet machine. Do not
put another `flock` around the loop, and do not delete the lock file:

```sh
block() {
  until
    python3 contrib/measure/retention.py quiet || return 1
    flock -x "$LOCK" python3 contrib/measure/retention.py run "$@"
    code=$?
    [ "$code" != 75 ]
  do :; done
  return "$code"
}
for n in 0 1 2 3 4 5 6 7 8 9; do
  block --phase cycles --block "$n" --out target/audit/cycles || break
done
for n in 0 1 2 3 4 5; do
  block --phase arenas --block "$n" --out target/audit/arenas &&
  block --phase timing --block "$n" --out target/audit/timing --session v0.11.2 --session HEAD || break
done
python3 contrib/measure/retention.py report target/audit/cycles target/audit/arenas target/audit/timing
```

`run` ends with 75 when the machine is not quiet or a session was disturbed.
It keeps the disturbed session under another name, and the same command runs
only what is lacking. Any other failure stops it: look before trying again.
Temporary copies have to be on tmpfs (`TMPDIR`). The tables of this report
come from the recorded sessions:

```sh
python3 contrib/measure/retention.py report contrib/measure/results/2027-01-02-phase-4-8-2-1/sessions.jsonl
```

The original audit browses only in blocks 0 and 1. To get six browsing
sessions per version, run three two-block campaigns in separate directories.
These also run startup and omit the one-arena diagnostic. Run on an idle
desktop with no other Tabletist or measurement open. Wait for quiet before
taking the lock. Each campaign rechecks under the lock for up to ten seconds.
If it times out, repeat the loop to resume.

```sh
for n in 1 2 3; do
  python3 contrib/measure/retention.py quiet &&
  flock -x "$LOCK" python3 contrib/measure/audit.py run --patience 10 \
    --kind desktop --out "target/audit/browsing-$n" --ref v0.11.2 --ref HEAD \
    --blocks 2 --tmpfs || break
done
```

Pool the six accepted readings for each version and state before taking the
median. The audit loader verifies each campaign is complete.

```sh
python3 -B - <<'PYTHON'
from collections import defaultdict
from statistics import median
import sys
sys.path.insert(0, "contrib/measure")
import audit

values = defaultdict(list)
for n in range(1, 4):
    _, blocks, _ = audit.load(f"target/audit/browsing-{n}")
    for block in blocks:
        for sample in block["samples"]:
            if sample["scenario"] == "memory, browsing":
                key = block["ref"], sample["operation"]
                values[key].append(sample["metrics"]["pss"] / 2**20)
assert len(values) == 12 and all(len(group) == 6 for group in values.values())
for key, group in values.items():
    print(*key, round(median(group), 1), "MiB")
PYTHON
```

## A session

A fresh process of a new, hash-checked copy on tmpfs, in the audit's
namespace, with the audit's synthetic SQLite file and one saved connection. Fifteen
times: a new tab, `select id, label, bucket from big`, its first 1,000 rows,
then all 100,000, then the tab is closed. Afterwards the app's own history has
to hold exactly 1,000 and 100,000 rows for each load. Each close is checked
by the tab strip and the footer's corner, which have to be as they were before
the first tab, and each loaded tab has to differ from that.

Every key and close is a compositor dispatch. Just before it the tool checks
that exactly one window of the app's class is open, that its address and
process are the ones it started, that the process runs the program under test,
that the window is on the measuring output and that it is the one captured. It
refuses to start beside another Tabletist, another measurement, or a measuring
output that exists.

The order of the sessions is balanced (`audit_stats.balanced_order`). The
primary figure is PSS five seconds after the last close. Two lines were fixed
before the candidate had any data: PSS over 126 MiB is high, and anonymous
memory over 78 MiB is the secondary sign. 126 is the middle of main's two
levels. It means something for 15 loads only.

## Deviations from the scripts that measured

The recorded sessions were taken with temporary scripts. `retention.py` is
their portable form, written afterwards. The sequence of keys, the checks of
rows and closes, the quiet and exclusion rules, the sandbox and the window
checks are the same. It differs in this:

| | Scripts that measured | `retention.py` |
| --- | --- | --- |
| Peak | `cycles` read memory every 50 ms from each load to its close | not sampled |
| Output | one of its own, at -30000x-30000, with its own rule variable | `measure.py`'s, at -20000x-20000 |
| Arenas | every arena, and every thread that ran over 2 ms in a load or a close | sums, arenas with over 5 MiB free, and the busiest pool thread of each load |
| Thread count, `arenas` | threads named `tabletist-db` (`pool` in the file) | all threads (`threads`), the helper's one included |
| `timing` | an opened tab checked after the three Down keys; memory once, at 5 s | checked before them; memory at 5 and 15 s |
| Machine | each second's readings kept | the verdict alone |
| A failed session | kept; run again if another window had come | stops, and is not kept |
| Other measurements | a fixed list of seven scripts | any Python running `measure.py`, `compare.py`, `retention.py` or `audit*.py` |
| Retries | up to 8 a round, then 3 rounds | as many as the loop above is given |
| Browsing | the audit's scenario behind the same window checks, and with one arena too | left to `audit.py` |

The lock commands of the recorded sessions, with `SCRIPTS` for their folder.
`quiet` and `round` were two steps of one script, which gave up after 8 tries:

```sh
LOCK="/tmp/tabletist-parallel-$(id -u)-performance.lock"
python3 -B "$SCRIPTS/run.py" quiet
flock -x "$LOCK" python3 -B "$SCRIPTS/run.py" round cycles --block N
flock -x "$LOCK" python3 -B "$SCRIPTS/run.py" round live --block N      # `arenas` here
flock -x "$LOCK" python3 -B "$SCRIPTS/run.py" round timing --block N
flock -x "$LOCK" python3 -B "$SCRIPTS/run.py" round desktop --block N
flock -x "$LOCK" python3 -B "$SCRIPTS/pairs.py" round cycles --block 10 --out "$SCRIPTS/out/independent"
flock -x "$LOCK" python3 -B "$SCRIPTS/pairs.py" round live --block 0    # parent and candidate
```

The candidate was built and tested under `flock -s` on the same file. `quiet`
ran without the lock, and `round` looked again under it for up to 20 seconds.

The planned order changed once. Another session's compilers, which did not use
the lock, spoiled `timing` for over two hours, so `cycles` was finished first,
then `arenas`, browsing and `timing`. `timing` then began again without the
one-arena session.

## Check of the tool

The portable tool was run once in each phase, with the loop above,
on the same two programs and data. [tool-check.jsonl](tool-check.jsonl) has
the sessions. They check the tool and are not part of the findings' counts.
What ran was the revision of `retention.py` before two fixes from review, so
its hash is not that of the file here. The fixes let two waiting `quiet`
commands pass each other, and have `report` name the exclusions of a phase
without an accepted session. Neither changes what a session does or records,
and no session was run again after them. `retention.py`, prior revision:
`24f048fc284613ab459e67e67b8d8263957145a6a96e82246b1334c2eb7ec3d1`, `arenas.c`
`b6aa8b18b59fd2aecd31e8f802dbf77ce7d8d77e1a4b5f99e741965ad394daa2`.

| Phase | Loads | Session | History | Settled PSS, MiB | |
| --- | ---: | --- | --- | ---: | --- |
| `cycles` | 15 | 0.11.2 | 30 runs, 15 closes | 99 | as recorded before |
| `cycles` | 15 | Main | 30 runs, 15 closes | 154 | high, 57 threads |
| `arenas` | 15 | Main | 30 runs, 15 closes | 103 | low, one busy thread, one arena with 22.5 MiB free in all, 29.7 in use |
| `timing` | 2 | 0.11.2 and main | 4 runs, 2 closes each | 99, 102 | 47 ms to all rows in both |

One more `arenas` session was excluded for swap, ended with 75 and was run
again, as it should be. Both levels and their signs came back with this tool.

## The rejected patch

Against 9845b7cc, in `crates/tabletist-db/src/sqlite.rs` alone, 271 lines
added and 2 removed, most of them tests. SHA-256 of `git diff --binary HEAD`:
`a472f78cc178a0803ec2913e15a556281397676c5740c1609e290058915a1126`. SHA-256
of the patched file:
`a3ca2808f81decd135cd161a5db7abd2142381cb5c45962f1818396cd82a77a7`. The [rejected patch](rejected.patch) omits a single space on a blank context
line. Applying it reproduces the exact source hash above.

1. `Conn::run_script` called `script(...)` inside the closure that `Conn::run`
   sends to the blocking pool, which holds the connection's lock. The patch
   wrapped that one call in `where_rows_go(limit, work)`.
2. For any limit but `u32::MAX` ("all rows"), `where_rows_go` called `work` in
   place.
3. For `u32::MAX` it started a thread named `tabletist-rows` with
   `std::thread::Builder::spawn_scoped` inside `std::thread::scope`, ran
   `work` on it and joined it at once. The pool thread waited meanwhile, so
   the lock, the interrupt, the stop flag and shutdown stayed as they were.
4. A panic of the thread was resumed in the caller, which matters in tests
   alone: the release profile aborts. If no thread could be started, `work` ran
   in place, with a warning in the log.
5. Eight tests covered which limits get a thread, the fallback, panics,
   interruption, a dropped run, shutdown, and errors with rollback. SQLite
   refuses the run-and-roll-back mode, so rollback was exercised with a
   failing statement in a write.

To repeat the rejected experiment in a disposable export, from the same
shell as the earlier commands, run the following once. The candidate uses
the parent's revision plus the patch. Its separate manifest entry records
the locally built binary's hash.

```sh
R=contrib/measure/results/2027-01-02-phase-4-8-2-1
C=target/retention-candidate
mkdir "$C" &&
flock -s "$LOCK" bash -euo pipefail -c '
  git archive 9845b7cc23f2b70ac06d09f2ed81cee2764eee1a | tar -x -C "$1"
  patch -p1 -d "$1" < "$2/rejected.patch"
  echo "a3ca2808f81decd135cd161a5db7abd2142381cb5c45962f1818396cd82a77a7  $1/crates/tabletist-db/src/sqlite.rs" | sha256sum -c
  cargo build --manifest-path "$1/Cargo.toml" -j16 --locked --release --target-dir "$1/build" -p tabletist --bin tabletist
' bash "$C" "$R" || exit 1
python3 - "$C" <<'PYTHON'
import hashlib, json, pathlib, sys
root = pathlib.Path(sys.argv[1])
exe = root / "build/release/tabletist"
manifest = json.loads(pathlib.Path("target/phase481/manifest.json").read_text())
digest = hashlib.sha256(exe.read_bytes()).hexdigest()
manifest["trial"] = dict(commit=manifest["HEAD"]["commit"] + "+rejected.patch",
                         binaries=dict(tabletist=dict(path=str(exe), sha256=digest)))
(root / "manifest.json").write_text(json.dumps(manifest))
PYTHON
block --manifest "$C/manifest.json" --session HEAD --session trial --phase cycles --block 10 --out target/audit/pair
```

## Exclusions

Rules from the audit: a compiler ran, memory pressure, over six busy CPUs for
more than a tenth of the session, or pages came back from swap. Nothing was
excluded for its result. The excluded sessions are in the files with their
reason.

| Phase | Session | Excluded | Level |
| --- | --- | --- | --- |
| `cycles` | Main, block 1 | 3, compiler | 2 high, 1 low |
| `cycles` | Main, block 8 | 1, swap | high |
| `cycles` | Main with one arena, blocks 3, 3, 7, 9 | 4, swap | low |
| `arenas` | Main, blocks 0 and 4 | 2, swap | high |
| `arenas` | Main with one arena, block 4 | 1, swap | low |
| `arenas` | 0.11.2, block 0 | 1, compiler | low |
| Browsing | Main, block 3; 0.11.2, block 4 | 2, swap | |
| `timing` | Main, blocks 1 and 2; 0.11.2, block 3 | 3, swap | low |
| `timing`, first start | all of block 0 | 15, compiler | low |

One more session of that first start, 0.11.2, was clean. It is marked excluded
because its round was never whole and `timing` began again. The repeats of
main's blocks 0, 1, 4 and 8 came out low where at least one excluded session
had been high. The levels follow the thread count in both, so this does not
change the finding, but the share of high sessions is uncertain for this too.

## The files

`sessions.jsonl` has one session a line, memory in KiB and times in ms.
`series` says which part it belongs to: `planned` and `added` blocks, the
`independent pair` run by Codex, the independent reviewer, the `candidate pair`, and the `first start`
of `timing`. `pss`, `private` and `anon` are read when connected, after each
load and each close, then at 5 and 15 s. `threads`, `pool` and `arenas` leave
the loads out. `settled` is the reading at 5 s. `peak_pss` is the sampled peak,
a lower bound. `workers` numbers the threads in the order they first read a
result, by CPU time and so as a proxy, and says `ended` for the candidate, whose threads were gone by the
time they were looked for. Process and thread numbers, machine readings and
the time of day were left out. `desktop.jsonl` has the browsing states and key
times. No pictures were kept.
