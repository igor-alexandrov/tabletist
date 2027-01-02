# Memory kept after large SQLite results, January 2, 2027

**Recommendation: change nothing in the program yet.** After fifteen
100,000-row results are loaded and closed, main settles at one of two
levels: about 102 MiB of PSS, 3% over 0.11.2's 99, or about 154, 55% over it.
The gap between the levels is consistent with glibc retaining freed memory,
once for each thread that read a result: what the allocator counts as in use
is the same at both, and what it counts as free is not. That does not rule out
a leak unrelated to the gap. The one change tried made it worse, 179.4 MiB,
and was rejected. No production code, earlier result or threshold changed.

[Versions, method, exact commands, deviations and exclusions](method.md) ·
[Every session](sessions.jsonl) · [Browsing sessions](desktop.jsonl) ·
[Programs, hashes and host](programs.json) · [Check of the tool](tool-check.jsonl)

This follows item 1 of the [Phase 4.8.1 priorities](../2027-01-01-phase-4-8-1/report.md#phase-482-priorities).
`HEAD` is main at 9845b7cc, the merge of #551. Main has since moved to
b2882875, which changes only the website and the WinGet packaging, so the
baseline stands for the measured source.

## What is kept

Each figure is a fresh process, five seconds after the fifteenth close, in
MiB of PSS. Blocks 0 to 5 were planned. Blocks 6 to 9 were added once the
split was seen. Every session's history shows all 30 runs with their whole row
counts, and every close was checked against the empty window.

| Block | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.11.2 | 96.6 | 99.1 | 99.2 | 98.7 | 99.2 | 99.6 | 98.8 | 98.9 | 99.3 | 98.7 |
| Main | **151.0** | 101.9 | 101.6 | **153.8** | **154.3** | 101.8 | **153.4** | **153.9** | 102.2 | **153.8** |
| Main, one glibc arena | 98.4 | 100.0 | 100.4 | 102.3 | 100.7 | 100.3 | 100.4 | 100.3 | 100.5 | 100.3 |

Main was high in 6 of 10 sessions, 0.11.2 in none of 10. A median over all of
main's sessions describes neither level, so the summary keeps them apart.
Medians in MiB, with the lowest and highest session, and the difference from
0.11.2. All but the peak are read five seconds after the last close.

| Sessions | Number | Peak PSS | PSS | Private | Anonymous |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0.11.2 | 10 | 99.0 | 99.0 (96.6 to 99.6) | 91.0 | 52.0 |
| Main, low | 4 | 101.8 (+2.8%) | 101.8 (101.6 to 102.2), +2.8% | 93.8 (+3.1%) | 52.4 (+0.8%) |
| Main, high | 6 | 153.8 (+55.3%) | 153.8 (151.0 to 154.3), **+55.3%** | 145.7 (+60.2%) | 104.2 (+100.4%) |
| Main, one glibc arena | 10 | 100.5 (+1.5%) | 100.3 (98.4 to 102.3), +1.3% | 92.3 (+1.5%) | 50.8 (-2.4%) |
| Parent, independent pair | 1 | 102.0 (+3.0%) | 102.0, +3.0% | 93.9 (+3.3%) | 52.4 (+0.7%) |
| Rejected candidate, independent pair | 1 | 191.9 (+93.8%) | 179.4, **+81.2%** | 171.3 (+88.4%) | 129.9 (+149.8%) |

The peak was sampled every 50 ms from each load to its close, so it is a lower
bound. Against its own parent the candidate's settled PSS is +77.4 MiB
(+75.9%). From close 7 to close 15 main grew by 0.1 to 0.2 MiB. Ten seconds
more returned nothing, although the idle threads had ended by then.

The share of high sessions belongs to this machine and load. Phase 4.8.1 also
saw levels between the two (115 and 138 MiB), which did not occur here.

## Why

Separate, instrumented sessions asked glibc what each arena holds after every
close. A preloaded helper answers, so their memory and times are not results.
The thread is the database thread that gained the most CPU time during a load
in the kernel's `schedstat`. That is a proxy for who read the rows: nothing
recorded which thread ran the job or made an allocation.

| Session | Blocks | Busiest threads over 15 loads | Arenas with over 5 MiB free | Free, MiB | In use, MiB |
| --- | --- | ---: | ---: | ---: | ---: |
| 0.11.2 | 0 to 5 | 1 | 1 | 20 to 21 | 29.5 |
| Main, low | 0, 1, 4 | 1 | 1 | 20 to 21 | 29.7 |
| Main, high | 2, 3, 5 | 5, in turn | 5 | 74 to 75 | 29.7 |
| Main, one arena | 0 to 5 | 1 or 5 | 1 | 16 to 17 | 29.7 |

- **Measured.** What glibc counts as in use does not differ between the levels.
  What it counts as free does, by about 14 MiB for each further busy thread.
  With one arena the busy thread may change and nothing more is kept. This is
  consistent with retention by the allocator. It cannot rule out a leak that
  is the same at both levels: in use rose by 0.3 MiB from the first close to
  the fifteenth, and that was not attributed.
- **Measured.** A high session has one database thread more when it connects.
  In `cycles` all six high sessions had 57 threads at five seconds and all
  four low ones 56.
- **From the source, not timed.** SQLite work runs on Tokio's blocking pool,
  which starts a thread only when none is idle. Main sends three more blocking
  reads at startup than 0.11.2 (approvals, the query library and descriptions,
  `crates/tabletist-core/src/backend/stored.rs`). Whether they overlap would
  decide the number of idle threads.
- **Inferred.** With five idle threads each load goes to the next one. With
  four the same one comes back, as it would if the jobs of a load were a
  multiple of four. These jobs were not counted.

One arena is a diagnostic. It was not tested for contention and is not
proposed as a setting.

### Where a closed result goes

Read in the source at 9845b7cc. The drops themselves were not instrumented.

- **Replacement.** A SQL tab holds one finished run
  (`crates/tabletist-core/src/model.rs`, `SqlTab::finish_run` and the
  `finish` it calls). When all rows arrive they take the place of the first
  1,000, which are dropped. A run that fails as a whole drops the result
  before it.
- **Closing.** The list behind Reopen closed tab keeps an editor's number,
  text, mode and the time it was opened, for the last 20 (`ClosedSql`,
  `remember_closed`). It has no field for rows, so they go with the tab.
- **History.** An entry keeps the statement, the connection, the database, a
  row count, times and the outcome (`crates/tabletist-core/src/history.rs`).
  It keeps no returned row.
- **Late replies.** An answer is taken only by the editor that still waits for
  that request on that session (`Event::SqlRan` in `src/app.rs`). One for a
  closed tab or a replaced run finds none and is dropped with its rows.

Nothing found there holds a closed result, which agrees with the equal in-use
figures. #551 is not the origin: it did not touch `sqlite.rs`, `history.rs` or
`stored.rs`, its changes to the files above are for ClickHouse, and Phase
4.8.1 saw the high level on 4c01db47, before it.

## The change that was tried and rejected

The patch ran a script that keeps every row on a named thread of its own,
joined at once, in the hope that glibc would hand the ended thread's arena to
the next one. [Method](method.md#the-rejected-patch) describes it in full and
has its hash. The [patch](rejected.patch) is data only. No build applies it.

Codex, as the independent reviewer, ran block 10 as a pair, parent and
candidate, and rejected the patch on it. The pair of arena sessions that was
running then was completed, and shows where the memory stayed. All four sessions were clean, with
30 runs and 15 closes.

| Settled, MiB | Instrumented | PSS | Anonymous | Arenas with over 5 MiB free | Free | In use |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Parent, independent block 10 | no | 102.0 | 52 | | | |
| Candidate, independent block 10 | no | **179.4** | 130 | | | |
| Parent, arenas, block 0 | yes | 153.8 | 104 | 5 | 74.6 | 29.7 |
| Candidate, arenas, block 0 | yes | **179.5** | 130 | 7 | 98.7 | 29.7 |

The candidate grew by about 13 MiB for each of the first seven loads. In the
arena session each of these left its memory in another arena (26 to 31, then
1), and then the count stayed at seven. So the expected reuse did not happen
from one thread to the next. In use ended equal to the parent's, which is again
consistent with retention and no proof that nothing leaked. Why glibc 2.44
chose those arenas was not traced. Two candidate sessions are enough to reject
it, both being above every session of main, and not enough to say how often it
does this.

The patch had passed formatting, clippy, documentation and the workspace's
tests (8,820 passed, 24 ignored, and those that need a database server
skipped). Tests of behavior do not see this cost.

## Time

Key to stable picture, medians of six clean sessions of each version, with
15 loads each, in ms. These sessions are not instrumented: no helper, and no
reading of memory until the last tab was closed.

| Operation | 0.11.2 | Main | Difference | 95% interval |
| --- | ---: | ---: | ---: | --- |
| First 1,000 rows | 47.9 | 47.8 | -0.1 (-0.2%) | -0.5 to +0.5 |
| All 100,000 rows | 47.8 | 47.9 | +0.0 (+0.1%) | -0.4 to +0.7 |
| CPU of one load | 87.7 | 88.7 | +0.9 (+1.1%) | -0.6 to +2.4 |
| Close the tab | 47.6 | 47.7 | +0.1 (+0.3%) | -0.2 to +0.6 |
| Move down a row, after the load | 47.8 | 47.7 | -0.1 (-0.2%) | -0.3 to +0.6 |

The intervals are `audit_stats.compare`'s: whole sessions are resampled, then
the loads in them. A separate implementation with another seed and 20,000
rounds gave the same bounds to within 0.1 ms.

All are within the audit's threshold. **All six of main's sessions were low**
(102 MiB), so nothing here says how fast a high one is. The candidate was
rejected before it was timed.

## Browsing

The audit's own browsing scenario, six sessions of each, median PSS in MiB.

| State | 0.11.2 | Main | Difference | Main, one arena |
| --- | ---: | ---: | ---: | ---: |
| Connected | 81.3 | 83.2 | +1.9 (+2.3%) | 82.2 (+1.1%) |
| Table tabs closed | 87.5 | 92.0 | +4.5 (+5.1%) | 88.4 (+1.0%) |
| 100,000 rows loaded | 102.0 | 108.3 | +6.3 (+6.2%) | 101.3 (-0.8%) |
| Results closed | 112.6 | 118.9 | +6.2 (+5.5%) | 101.3 (-10.1%) |
| More tabs opened and closed | 91.2 | 97.7 | +6.5 (+7.1%) | 101.3 (+11.0%) |
| Connection closed | 91.5 | 97.9 | +6.5 (+7.1%) | 101.6 (+11.0%) |

Private memory has the same differences in MiB, 2.6 to 7.8%. Percentages are
against 0.11.2.

Main's sessions do not split here. The steady 4.5 to 6.5 MiB from "table tabs
closed" on is over the audit's threshold, and **its cause was not traced**.
One arena ends higher than main, another reason not to ship it. No key time of
this scenario got slower.

## What is open

1. Time the startup reads, count the blocking jobs of a load and record which
   thread runs each. That would turn the inferred half of the cause into a
   measured one.
2. A change would have to keep large reads on one thread, or need less memory
   to read them, without an idle thread for each connection and without
   changing cancellation, queues or shutdown. A permanent thread for each
   connection was considered and refused for these reasons.
3. Hold any candidate to at least ten clean sessions against main with
   `retention.py`. Main alone is low 4 times in 10, so a few low sessions
   prove nothing.
4. Trace the steady browsing difference on its own.

Linux with glibc 2.44 on one machine only. No inference for macOS, Windows,
musl, other engines, or longer use than fifteen loads.
