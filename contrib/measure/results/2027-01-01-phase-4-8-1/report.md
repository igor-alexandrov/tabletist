# Tabletist performance audit, January 1, 2027

**Recommendation: proceed with the release.** On this Linux machine we
found no material slowdown in desktop startup or browsing since 0.11.2,
or in comparable commands since 2026.12.2. The largest desktop difference
was temporary memory retention after closing large results. The largest
distribution change was the second executable in the Windows package.
Neither finding warrants an emergency change. No production code, public
benchmark or CI threshold changed.

[Versions, host, methods and reproduction](method.md) ·
[Distribution analysis](distribution.md) · [Raw JSON](raw.json.gz) ·
[All comparisons](summary.json.gz) · [Original disk samples](disk-raw.json.gz) ·
[Disk comparisons](disk-summary.json.gz)

Numbers below are medians from the second, controlled series. The first
series showed an apparent 11.4 MiB startup regression. Copying identical
binaries changed their resident code by comparable amounts. We therefore
repeated **every** block with fresh executable copies on tmpfs. Both runs
are retained. Use the second for release comparisons and the first to
understand the range an installed copy can show. [Mapping probes](maps.jsonl)
explain why.

## The window with programmatic access off

Four blocks of five counted warm launches per build and condition. Times
in ms. An empty settings folder is a fresh profile. First frame is the
compositor mapping the window. Settled is the first capture of the picture
held for half a second. Neither measures readiness for input.

| Scenario | 0.11.2 | 2026.12.2 | 2026.12.3 | Main | Main minus 0.11.2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh first frame | 89.67 | 89.46 | 89.91 | 90.29 | +0.62 |
| Fresh settled | 90.41 | 90.09 | 90.53 | 90.84 | +0.44 (+0.5%) |
| 12 saved connections, settled | 84.48 | 84.83 | 84.45 | 84.43 | −0.05 |
| Demo settled | 132.95 | 133.44 | 133.21 | 133.17 | +0.22 |
| Three SQLite tabs restored, settled | 111.47 | 111.54 | 111.50 | 111.71 | +0.24 |

The fresh settled difference has a block-bootstrap 95% interval of −2.68
to +2.91 ms, inside the 5 ms and 5% materiality rule. No startup result
supports a material improvement either. The public 90 ms figure is for
0.11.1. Its 147 MiB connected figure includes graphics memory. Do not
replace it with process-only PSS. Refresh the public first screen, demo,
loaded result, cold binary and AppImage measurements together on a release
build using the original procedure. The older comparative figures from
#486 were collected in separate batches.

## Memory and idle CPU

Process PSS in MiB, excluding GPU accounting. Three idle windows per state,
one second after settling followed by five seconds of CPU observation.
Browsing and result states have two independent sessions. The same 1,000
rows are requested per page. The application has 55 threads at fresh idle
on both endpoints. Median RSS is 121.4 versus 123.1 MiB, private memory
66.6 versus 68.2 MiB. Private includes clean file-backed pages.

| State | 0.11.2 | 12.2 | 12.3 | Main | Change |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh idle | 74.62 | 76.42 | 76.67 | 76.28 | +1.66 (+2.2%) |
| Saved connections | 74.16 | 76.18 | 76.30 | 76.29 | +2.13 |
| Demo | 83.14 | 84.10 | 84.79 | 84.59 | +1.46 |
| Restored | 82.45 | 85.13 | 85.17 | 85.11 | +2.66 |
| SQLite connected | 81.18 | 83.42 | 83.59 | 83.26 | +2.08 |
| Table tabs closed | 87.47 | 91.54 | 91.60 | 92.53 | +5.07 (+5.8%) |
| First 100,000-row result loaded | 101.89 | 107.81 | 108.07 | 107.91 | +6.02 (+5.9%) |
| Both result cycles finished, tabs closed | 101.90 | 118.41 | 118.66 | 117.95 | +16.04 (+15.7%) |
| 15 more table open/close cycles | 96.44 | 97.17 | 97.43 | 96.70 | +0.26 |
| Disconnected | 96.68 | 97.44 | 97.57 | 97.00 | +0.32 |

Idle CPU as a percent of one core was 0.008% versus 0.014% fresh,
0.093% versus 0.067% in demo and 0.096% versus 0.069% restored. These
short windows provide little evidence about infrequent background work.

## Browsing and SQL

Key dispatch to stable picture in ms. These include client, database,
compositor and capture costs. Capture resolution is about 17 ms. A
newer structure view contains additional information.

| Operation | 0.11.2 | 12.2 | 12.3 | Main |
| --- | ---: | ---: | ---: | ---: |
| Open table from quick open | 50.0 | 50.6 | 49.6 | 49.8 |
| Next page | 33.4 | 33.5 | 33.3 | 33.6 |
| Structure | 33.2 | 33.2 | 33.4 | 33.3 |
| 50-column table | 50.0 | 49.8 | 50.2 | 50.5 |
| Group 1,000,000 events | 150.0 | 150.5 | 150.1 | 150.2 |
| First 1,000 rows | 33.2 | 33.5 | 33.1 | 33.7 |
| Show all 100,000 | 50.1 | 50.4 | 50.6 | 50.2 |

The fixture uses deterministic expressions, indexed IDs, 10,000 customers,
100,000 orders, a 100,000-row grid, 1,000,000 events and separate wide and
nullable text tables. The CLI exercises point and range lookups, a LIKE
scan, ordered results, a window function where allowed, joins, aggregates
and JSON/CSV output. The SQLite shell's main-round medians were 0.87 ms
for SELECT 1, 1.71 ms for 5,000 rows and 122.27 ms for the aggregate.
These give context only. Its SQLite build, output and startup differ.
No subtraction isolates driver, decoding or presentation time.

## Commands, service and standalone access

0.11.2 lacks the new database commands. Its desktop --version took 1.58
ms versus 1.67 on main. Each ordinary command below has 32 counted calls.
Times include process launch and reading the output. First byte, process
CPU, bytes and peak client RSS are also recorded. A warm server and a
standalone process have different connection lifetimes.

| SQLite operation, ms | 12.2 | 12.3 | Main |
| --- | ---: | ---: | ---: |
| Desktop-backed SELECT 1 | 2.48 | 2.41 | 2.47 |
| Service-backed SELECT 1 | 5.54 | 5.67 | 5.73 |
| tabletist-cli SELECT 1 | 2.98 | 2.91 | 3.01 |
| tabletist --standalone SELECT 1 | 3.33 | 3.37 | 3.36 |
| Desktop-backed 5,000 rows | 7.51 | 7.80 | 7.60 |
| Service-backed 5,000 rows | 11.00 | 11.07 | 11.15 |
| tabletist-cli 5,000 rows, JSON | 5.46 | 5.48 | 5.52 |
| tabletist-cli 5,000 rows, CSV | 5.74 | 5.54 | 5.56 |
| tabletist-cli aggregate | 118.26 | 118.48 | 117.72 |
| tabletist-cli machine-readable help | 2.42 | 2.39 | 2.38 |
| tabletist-cli doctor | 1.99 | 1.83 | 1.87 |

Main's standalone DuckDB baseline is 38.12 ms for SELECT 1, 41.01 ms for
5,000 rows and 38.96 ms for the aggregate. Short queries cost more than
SQLite, while this particular aggregate finished much sooner. Different
engines make this a workload comparison only. Four additional checks of
the two standalone entry points across both engines validated the sum
499,500,000 over one million events.

[PostgreSQL 17](postgres.json) and [MySQL 8.4](mysql.json) took 13.70
and 4.09 ms respectively for the same 50-row indexed read from 1,000
synthetic orders. Each is one session with 32 counted standalone CLI calls
on main. This includes connection establishment. No earlier build or TLS
comparison was made on those servers.

### How much does access cost?

With two matching synthetic profiles, enabling desktop access on main
changed idle PSS from 80.43 to 83.23 MiB (+2.81 MiB). The on-profile
reached 101.71 MiB after the command sequence. This isolates the switch
for that fixture. It cannot price the entire architecture. The release
programs used a private bus and throwaway GNOME keyring. The numbers
exclude the separate keyring daemon and D-Bus process.

| Service alone | 12.2 | 12.3 | Main |
| --- | ---: | ---: | ---: |
| Start command, ms | 9.75 | 9.86 | 9.75 |
| Status, ms | 3.56 | 3.57 | 3.51 |
| Stop command, ms | 28.36 | 28.31 | 28.28 |
| Idle PSS, MiB | 25.44 | 25.49 | 25.38 |
| PSS after requests, MiB | 36.98 | 37.38 | 37.84 |
| Idle CPU, % of one core | 0.017 | 0.016 | 0.017 |

Startup was followed by a status check for background readiness.
The service used 29.54 MiB RSS, 25.25 MiB private and 39 threads at
idle. After requests, opening a window alongside it gave about 100 MiB
combined PSS (30.02 service plus 70.28 window, sampled in succession).
Adding RSS would count shared pages twice. This is a different state
from the initial idle measurement.

### Agent workflows on main

Discovery starts six processes (connections, capabilities, schemas,
tables and two descriptions). Investigation uses search, describe, lookup,
a grouped join and a page. Each workflow has 16 counted repetitions and
includes the harness reading and checking answers. CPU is cumulative
client CPU. Peak is the largest client peak in the sequence.

| Mode | Discovery ms | Investigation ms | Discovery CPU ms | Output bytes | Peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Desktop SQLite | 16.00 | 21.59 | 12.36 | 6908 | 16.3 |
| Service SQLite | 36.81 | 38.96 | 13.96 | 6908 | 16.2 |
| tabletist-cli SQLite | 19.32 | 25.12 | 17.01 | 6380 | 19.1 |
| tabletist --standalone SQLite | 21.45 | 26.91 | 19.01 | 6380 | 19.5 |
| tabletist-cli DuckDB | 142.53 | 185.93 | 161.53 | 6430 | 52.2 |

For 100-row reads the desktop delivered 339 / 1,259 calls per second
with one / four readers, the service 159 / 482, standalone SQLite 291 /
1,078 and standalone DuckDB 25 / 96. Four-reader command p95 was 2.91,
10.13, 4.01 and 43.08 ms respectively (256 calls per mode). No unexpected
failures occurred in accepted blocks. A deliberate bad-column refusal
in the recovery workflow is validated separately. The published query
workflow measures parameter binding. Throughput includes harness costs.

## Findings and next decisions

Of 1,848 exploratory comparisons, 11 crossed the regression threshold,
all memory metrics at three related browsing checkpoints. There were
no material improvements. Another 150 comparisons were inconclusive
and 92 had intervals on one side of zero but inside the practical
threshold. These are not independent hypotheses. Confidence intervals
from two to four blocks are descriptive, without correction for multiple
comparisons. A small change on a short command can fall below 0.5 ms.
Relative differences near zero, especially idle CPU, have little meaning.

P0 would mean exhaustion, uncontrolled growth or serious failure. P1
would materially slow frequent work or persistently raise common idle
costs. P2 covers bounded but noticeable costs. P3 covers small changes
with limited demonstrated impact. No P0 or P1 regression was established.

### Phase 4.8.2 priorities

1. **Trace large-result retention (P2, moderate effort).** In the desktop
   group, close the paged and wide tables, load the first full result,
   then close both SQL tabs after the second pass. PSS differences from
   0.11.2 were +5.07, +6.02 and +16.04 MiB. The respective exploratory
   intervals are +3.98 to +6.16, +5.57 to +6.47 and +15.04 to +17.04 MiB.
   Private memory moved almost identically. This pattern was present by
   12.2, before the latest DuckDB change. The gap after further tab use
   fell below 1 MiB. Confidence is moderate for the sequence and moderate for
   an allocator contribution. The separate [five-load probe](cycles.jsonl) lacks the
   preceding browsing and concurrent aggregate tab. One of three
   main sessions reached 138 MiB. In the [15-cycle follow-up](long.jsonl),
   the three 0.11.2 sessions settled at 98.7 to 98.9 MiB and main at
   114.7, 153.5 and 153.1 MiB, five seconds after closing the last tab.
   Median excess was 54.3 MiB (+55%). The largest jumps were anonymous
   pages, about 13 MiB at a time. All three main sessions added less
   than 0.5 MiB in total from close seven to close fifteen.

   Repeating main with [one glibc arena](arena.jsonl) in the child alone
   brought settled PSS to 100.1, 102.3 and 100.4 MiB. This supports a
   contribution from allocator retention. SQLite work runs on Tokio's
   blocking pool (`crates/tabletist-db/src/sqlite.rs`), so worker-specific
   arenas are a plausible mechanism. Thread assignment and live heap
   sizes were not measured. A particular commit, a memory leak and a
   safe allocator tuning have not been established. Run
   `python3 contrib/measure/audit_maps.py --cycles --loads 15` and repeat
   with `--one-arena` to isolate this diagnostic. No latency comparison
   uses that setting. Trace row buffers through App::show_all_rows,
   result replacement and tab destruction, and compare live allocation
   bytes with anonymous RSS between passes. Test whether allocation reuse
   or fragmentation explains the temporary footprint before introducing
   caches or trimming. Aim to reduce the post-close excess without slowing
   the next load. Changing ownership risks stale results and premature
   disposal while a tab is still in use.
2. **Reduce repeated DuckDB opening work (new baseline, high effort).**
   Reproduce with standalone discovery. Connections and capabilities
   take 3.25 and 3.40 ms, but schemas, tables and each description take
   about 33 ms. Each fresh database-using command goes through
   `standalone/gateway.rs` and `duck/snapshot.rs`. Opening configures a
   connection, attaches the snapshot, checks restrictions and reads the
   catalog. Four of six steps pay that path. The pattern is clear, but
   the split between initialization, checks and catalog SQL is unknown.
   Profile each in a separate diagnostic build. Test reducing duplicate
   catalog scans or returning related metadata in one bounded operation.
   Preserve all checks on snapshot identity, policy, visibility and audit.
   High potential benefit for agents doing repeated short reads, high
   correctness risk if metadata outlives its authorization.
3. **Profile service requests (existing cost, moderate effort).** Repeat
   the same discovery and four-reader scenarios against desktop and
   service. Discovery costs about 21 ms more via service. The service's
   `backend/agents/gate.rs` requires an approval check begun after the
   request arrived. The embedded desktop keeps policy current itself.
   Measure check, keyring and dispatch times independently. Look for
   duplicate work within a check or among eligible concurrent requests.
   Confidence is high in the gap and low in its breakdown. Security risk
   is high if decisions are cached across calls. Keep revocation semantics.

Windows package size is a separate P2 packaging investigation, with
[member-level evidence and compatibility risks](distribution.md).
For users on metered connections it may be more valuable than service
latency work. None of these proposals has a demonstrated speedup yet.

### Phase 4.8.3 monitoring

On a dedicated Linux host, interleave the previous release with a pinned
candidate weekly. Save hashes, a fresh-copy control, idle PSS, 100,000-row
lifecycle, first and settled frame, validated short calls, service idle and
discovery and DuckDB metadata. Track release download and member sizes
separately. Require a second quiet run for a material change. Review
intervals, absolute costs and failures before alerting. Keep this advisory
until between-day variation and independent copy effects are known.

### Limits

No runtime inference for Windows, macOS or ARM. No comparison with the
unfinished ClickHouse SQL work. UI key timings include capture delay.
Interaction checks covered representative pictures and persisted tabs,
not every visible cell. SQL validates results separately. UI connection
opening, filter and sort controls, tab switching, cancellation and time
to verified interactivity were not isolated. The existing picture sampler
does not expose those boundaries or verify the cancelled server operation.
The service sample includes neither long-idle login behavior nor a real
user's credential store. The mandatory standalone audit log runs on tmpfs.
Its cost was not isolated by disabling it. No long-term leak, tail guarantee
or full-architecture memory attribution can be inferred.
