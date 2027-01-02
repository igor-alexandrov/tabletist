# The performance audit

`audit.py` compares release builds of several versions: the window, the
background service, the commands programs use, and standalone mode. It needs
the tested Arch Linux environment, a user whose UID is 1000, Hyprland, `bwrap`, `grim`,
`gnome-keyring`, D-Bus, `sqlite3`, `pacman`, `powerprofilesctl`, a C compiler,
Rust, Python 3.11+ and subordinate IDs for `unshare --map-auto`. The audit uses
the window handling and memory measurements from `measure.py`.

UID 1000 is not a default that can be changed: the runtime folder inside the
namespaces is `/run/user/1000`, standalone mode is run as that user, and the
scenarios stop under any other.

## Running it

From the root of the repository, after `build_audit.py` (`README.md` has its
command). The scripts are not executable: they are given to `python3`.

```sh
python3 -m unittest discover contrib/measure
python3 contrib/measure/audit.py prepare
python3 contrib/measure/audit.py run --quick --blocks 1 --out target/audit/pilot
python3 contrib/measure/audit.py report --pilot target/audit/pilot
python3 contrib/measure/audit.py run --out target/audit/run
python3 contrib/measure/audit.py report target/audit/run
```

`prepare --ref v2026.12.3` builds one version's seeder alone, `run --ref` and
`run --kind` take a part of the plan, and both can be given more than once.
`report --to FOLDER` writes `summary.md` and `summary.json` to a folder that
is there already; without it they go beside the blocks.

The whole run is 40 blocks: four of each of four versions' windows, and four of
each of three versions' service and standalone mode. Expect about 50 minutes on
a quiet machine, and more for blocks that are run again. During it:

- build nothing and run no tests, in any checkout: a compiler in a block
  spoils it, and a `tabletist` process that is open stops the run;
- keep the screen from locking or turning off, and leave the keyboard alone:
  the windows are real, and keys are sent to them;
- keep the power profile as it is: it is part of the campaign.

A run that stops (a machine not quiet for half an hour, a block spoiled three
times, a wrong answer) says why. The same command goes on from there.

The programs come from `target/phase481/manifest.json`, which
`build_audit.py` writes: the path, size and SHA-256 of each. A program that is
not the file the manifest names is not run.

`--quick` is a pilot: it checks that every step does what it says, and leaves
pictures to look at. `report` refuses it unless told `--pilot`.

`prepare` builds a small seeder (`seed.rs`) against each version's own crates,
in the folder that version was built in: wait until no other build uses it. It
takes the version's lock file, release profile and patched crates, and stops
before the build if a package would differ from the release's. The connections
and approvals it writes are the ones that version writes itself.

A run's folder holds one campaign: its plan, programs, data, tools and machine.
The same command goes on with it and runs only the blocks that are lacking; a
changed tool or program needs a new folder, and so does a change to the report
alone, as `audit.py` and `audit_stats.py` are among the tools. Use a fresh output directory to preserve previous generated summaries and pictures.
`report` refuses a campaign that is not whole.

`report` can be run again on a finished run after its own code has changed. It
checks each block against the campaign kept beside it, and not against the
tools as they are now. The hashes in `summary.json` are therefore of the tools
that collected the blocks, not of those that wrote the summary.
For the run of 2027-01-01 the report was changed after its blocks were
collected and looked at: wakeups and the peak of a live process were left out,
and two verdicts got other names. The samples, the thresholds, the intervals
and the rules of the verdicts stayed as they were.

## Memory kept after large results

`retention.py` loads and closes 100,000-row SQLite results in fresh processes
and shows each of them, since main settles at one of two levels. It uses this
audit's programs, data, namespace and exclusions. Unlike `audit.py` it runs one
block a command and ends with 75 when that has to be given again, so that a
lock shared with builds is not held while it waits. `--phase arenas` preloads
`arenas.c` to read glibc's own account, and is a diagnostic: take no memory or
time from it. The commands are in the
[method of Phase 4.8.2.1](results/2027-01-02-phase-4-8-2-1/method.md#commands).

## What keeps it from your own Tabletist

Tabletist uses `/run/user/UID` whatever `XDG_RUNTIME_DIR` says, so a changed
environment does not separate two of them. Each block runs in a mount
namespace that has only what is named in `isolated`: the system's folders
read-only, the compositor's two sockets, the graphics device, and an empty
home, runtime folder and `/tmp`. There is no network, and the session bus and
the keyring are the block's own. The seeder and the scenarios stop if they
find themselves anywhere else.

Standalone mode trusts fixed paths owned by root, so it runs in
`standalone-jail.sh`, whose root is a folder of ours seen as root's.

The windows are real: they open on the compositor that is running, and a run
does not start while a Tabletist is open.

## What a number is

- A block is one version's run of a whole set of scenarios, and versions take
  turns. The window's four versions in four blocks are balanced: each has each
  place once and follows each other one once. Three versions in four blocks
  cannot be: in service and standalone mode HEAD goes first twice,
  v2026.12.3 second twice and v2026.12.2 last twice, and HEAD never comes
  straight after v2026.12.2. Six blocks would balance them.
- The first round of starts, tables and pages, commands and workflows in a
  block is a warm-up and is left out. These have none, and all they measure
  counts: SQL run in the window and the loading of 100,000 rows, two rounds
  each; the readers, whose query the commands before them have run already;
  and idle and memory readings, which are taken once at each point.
  Nothing here is a cold start from disk.
- A command's time is from its `fork` to its exit, measured by
  `clock.c`; its CPU and its peak memory are that command's alone. Each answer
  is compared with what Python's own `sqlite3` says, columns, NULLs and every
  row, after the clock stopped.
- A key's time ends with the first capture of the picture that then stays. It
  includes the compositor and the capture, so it is an upper bound in steps of
  one capture, about a frame or two; a difference under that is not seen.
- A workflow's `wall_ms` has the checks between its commands in it, as an
  agent reads too; `commands_ms` has not.
- PSS shares a page among the processes that map it, and `private` has only
  the pages no other maps. Both fall for a service when a window of the same
  program opens beside it, with nothing freed: for the two together, add their
  PSS. Graphics memory is counted apart, and `pss_gpu` is both.
- "After the commands" and "closed" are read a second or so later: memory the
  process keeps then, which is not by itself a leak.
- The blocks keep two figures that the summary leaves out. `wakeups_per_s`
  compares sums over the threads alive at each reading, so it is wrong, even
  negative, when one ends in between. `peak_rss` of a live process (`VmHWM`)
  was seen to fall later in the same process, as a peak cannot. A command's
  `peak_rss`, which the kernel gives at its exit, stays.

A block does not count if a compiler ran in it, if more than 6 CPUs were busy
for over a tenth of it, if memory was short, or if pages came back from swap.
It is kept under another name and run again, three times at most. A wrong
answer is a failure and is not tried again.

Intervals are bootstrapped over blocks and then the samples in them. With four
blocks they are exploratory. A 95th percentile is given from 100 samples on.
A change counts when it passes both its share and its amount
(`THRESHOLDS` in `audit_stats.py`), which were set before any data was taken.
The verdict is about the whole interval against that threshold:

| Verdict | The interval |
| --- | --- |
| regression, improvement | is past the threshold |
| below threshold, interval excludes zero | is inside the threshold, on one side of zero |
| within threshold | is inside the threshold, with zero in it |
| inconclusive | crosses the threshold |

"Within threshold" does not say that nothing changed. For a command of 3 ms the
threshold is 0.5 ms, a sixth of it: read the interval too.

## What is compared with what

- v0.11.2 has the window alone: no command that reads and no service.
- Standalone mode reads DuckDB files from HEAD on, so those figures have
  nothing before them. There a search looks at table names and not at columns,
  and `row_number` is refused to agents, so the window-function query is left
  out.
- The window with programs off and the one with them on are each the first in
  a home and a keyring made for it, before any call, so the setting is all that
  differs.
- From v2026.12.2 on the structure page describes a table, and v0.11.2's does not:
  the newer picture has more in it, and "show the structure" is not like for like.
- `sqlite3`'s own shell runs the same SQL on the same file, for scale.
- PostgreSQL and MySQL are measured apart, by `audit_servers.py`.

## What it assumes, and does not show

- One machine, one compositor, one graphics driver, one data set and one shape
  of traffic. It says how versions differ here, not what another machine sees.
- Everything is warm: files are in the page cache, and the first round of a
  block is left out. The first start after a boot is not measured.
- The machine is a desktop in use. The gate rejects compilers, load, short
  memory and swapping; it does not reject heat or clock changes, though each
  second's temperature is kept with its block. Taking turns spreads them over
  the versions, but not evenly where there are three, nor when rejected blocks
  put the versions of one round far apart in time.
- Every block runs the same one copy of each program. Blocks repeat the starts
  and not the copy, so an interval on RSS, PSS or `private` does not cover what
  depends on the file: where it lies, or how the kernel has cached it. Compare
  several fresh copies before a difference in memory is put down to the code.
- A block that needed a second try says so in the summary. Every rejected
  attempt is kept and listed; none is dropped for its figures.
- Idle figures are of 5 seconds in each of three blocks for the starts, and
  four for the service: enough to see a busy loop, not a rare timer. Browsing
  is in two blocks, and its memory figures are two samples. Read a verdict on
  those as a hint, whatever its interval.
- There are well over a thousand comparisons, and no correction for that. Some will pass
  a threshold by chance: a finding needs a second look, such as the same
  change in related operations or a run of its own.
- `SELECT` answers are checked in full. What the window shows is checked by
  eye, from the pictures of the first block.
- Commands are started by the harness one after another with its checks between
  them. Four readers are four threads of the harness, whose own work is in the
  throughput and the same for every version.
- The seeder is built from each version's code but is not one of its programs,
  and its hash is not in the campaign.

## Controlling file placement

Use `run --tmpfs` with a new output directory for the controlled comparison
in the January report. It requires an executable tmpfs mounted at /tmp.
It verifies a fresh copy of the programs for every block, before the quiet
check. The data and profiles have the same placement in both campaigns.

`python3 contrib/measure/audit_maps.py` reads Linux smaps after a fresh
window settles and one more second passes. It alternates version order over
three rounds. For each version it runs the existing copy, a new copy under
target and a new copy on /tmp, in that order. Check the filesystem types
with `df -T target /tmp`. Both diagnostics print one JSON object per
observation to stdout, in KiB. Keep these separate from latency runs.
The `anonymous` group includes bracketed mappings and those with no path.

`python3 contrib/measure/audit_maps.py --cycles` instead compares the
oldest and newest version on /tmp, three sessions each. It records mappings
before, during and after five loads of the 100,000-row result and after
another five seconds. This diagnostic starts from a single connection with
no prior browsing. The main campaign loads two such results after browsing
several tables. The different histories can lead to different retention.

Pass `--cycles --loads 15` to repeat the longer follow-up. Both mapping
diagnostics wait for a quiet machine before each process. They do not
record second-by-second interference, so use them to examine mappings,
never to infer timings.

To investigate glibc retention, run `audit_maps.py --cycles --loads 15
--one-arena` through Python. It runs only the candidate, with
`MALLOC_ARENA_MAX=1` set inside the new namespace. This is a diagnostic
intervention. Do not mix these samples with default memory or latency
measurements. The setting is not a recommended production change.
