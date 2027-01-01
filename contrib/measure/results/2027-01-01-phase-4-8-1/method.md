# Reproducing the January 1 audit

All release builds used rustc 1.98.0 (88d9e12ae), x86_64-unknown-linux-gnu,
thin LTO, one codegen unit, stripping, panic abort and each revision's own
locked dependencies. [Manifest](manifest.json) has commands, bytes, executable
and lock hashes and the loader dependencies. `HEAD` throughout means the
candidate pinned on January 1, including #548 and #549. No code from the
parallel ClickHouse SQL branch was measured.

| Ref | Commit | Version reported by the source |
| --- | --- | --- |
| v0.11.2 | 90dd0ef3f379aac04d3316f1ae6bd7c2d10a55d7 | 0.11.2 |
| v2026.12.2 | a5102484d5f542af5c9bb0a0872250462ad6e04d | 2026.12.2 |
| v2026.12.3 | 3b86e19e03a0126be2a9d8acd16297f9d4e9ac72 | 2026.12.3 |
| HEAD | 4c01db4798285bc8e4bc46e69909655086e87167 | 2026.12.3 |

The last release and main report the same version. Check the SHA.
2026.12.3 changed the SSH library and packaging, so both December releases
were tested. The 2026-12-29 local comparison ended at 690ab650. It was
consulted for design only. Its service isolation did not mask the fixed
runtime directory.

## Machine and protocol

Ryzen AI MAX+ 395, 32 logical CPUs, Radeon 8060S, 125 GiB RAM. Omarchy Linux
7.3.10-6, Hyprland 0.57.2, Mesa 26.3.1, grim 1.5.0, Python 3.14.10,
SQLite shell 3.54.1, gnome-keyring 51.1. The CPU governor, EPP and power
profile were performance. Preflight saw 108 GiB available, no active swap
traffic, low disk activity and six running Docker containers. No system
settings changed. The host ran other builds intermittently. The first
campaign took longer than the second because of them.

See [the runner](../../AUDIT.md) for the checks and thresholds and
[build and server instructions](../../README.md#engineering-audit).
After building and preparing the fixtures, from the repository root:

```sh
python3 contrib/measure/audit.py run --out target/audit/disk
python3 contrib/measure/audit_maps.py > target/audit/maps.jsonl
python3 contrib/measure/audit.py run --tmpfs --out target/audit/controlled
python3 contrib/measure/audit.py report target/audit/controlled
python3 contrib/measure/audit_maps.py --cycles > target/audit/cycles.jsonl
```

Run one command at a time. `--tmpfs` needs an executable tmpfs on /tmp.
It creates and verifies a new copy of each binary per block. The datasets
are unchanged. These are warm-cache tests. No global cache eviction, cold
installation, first input response or AppImage runtime was tested.

Two 40-block series use the same commands. Each has four blocks per
version and mode. The three newer revisions support the service and
standalone modes. Each block records a second-by-second machine trace.
The gate requires three seconds below 2.5 busy CPUs with no detected
compiler or memory pressure. Discard the whole block for any observed
compiler, over six busy CPUs for more than 10% of readings, any memory
pressure or increased swap-ins. Brief activity between samples can escape
detection. The first series retained nine excluded attempts (four 12.2
and five main desktop blocks, all for compilation). After three failed
attempts the run was resumed without relaxing the criteria. The first
desktop round consequently spans about an hour. No process was stopped
to obtain a quiet interval.

## Why there are two campaigns

The original files gave 75.1 and 86.5 MiB PSS at fresh startup on 0.11.2
and main. Even the service appeared to jump from 25.8 to 33.5 MiB since
12.2. Three further launches per executable localized this to clean
file-backed pages. We then ran 36 more launches, in alternating version
order and fixed placement order. The table shows median MiB from smaps
one second after visual stability. Each disk copy and tmpfs copy was new
and hash-checked. The original was the exact file used in the first run.

| Build | Original PSS | New disk copy | tmpfs | Executable mapping on original / disk / tmpfs | Anonymous group on tmpfs |
| --- | ---: | ---: | ---: | --- | ---: |
| 0.11.2 | 75.17 | 84.82 | 75.01 | 20.90 / 28.93 / 20.71 | 28.30 |
| 12.2 | 75.93 | 89.03 | 76.12 | 24.10 / 35.74 / 24.26 | 28.52 |
| 12.3 | 76.09 | 87.83 | 76.09 | 24.03 / 34.39 / 24.08 | 28.51 |
| Main | 86.16 | 88.04 | 76.24 | 33.25 / 35.11 / 24.40 | 28.51 |

The executable mapping is the program's r-xp segment. The anonymous group
includes unnamed and bracketed mappings. Varying file placement alone
shifted the same build by up to 13 MiB. File-backed pages are reclaimable.
Fault-around and page-cache layout are plausible explanations, not proven
causes. These observations rule out attributing the whole difference to
the new architecture. The repeated tmpfs series controls this confound
for comparisons. It does not predict the absolute footprint of an installed
binary. Disk results remain available in full.

## Raw data

Each gzip file holds JSON. Each raw object maps the original file names
to the original JSON values. Campaign metadata includes the planned matrix,
tool hashes, host and fixture hashes. Attempts include status, exclusions,
machine samples and all operations, including warm-ups. The disk campaign
used the runner before the reporting corrections documented in AUDIT.md.
Both summaries use the corrected reporting code. To regenerate either
summary, set the filename to `raw.json.gz` or `disk-raw.json.gz`.

```sh
cd contrib/measure/results/2027-01-01-phase-4-8-1
out=$(mktemp -d)
python3 - "$out" raw.json.gz <<'PY'
import gzip, json, pathlib, sys
for name, body in json.load(gzip.open(sys.argv[2])).items():
    path = pathlib.Path(sys.argv[1]) / pathlib.Path(name).name
    path.write_text(json.dumps(body))
PY
python3 ../../audit.py report "$out"
```

The small server samples use independent loopback containers and an
ephemeral audit log. They cover the pinned standalone CLI only. The
mapping diagnostics are separate from latency samples. No screenshots,
generated databases or credentials are included.

In the controlled series all 40 blocks passed without retries. The monitor
recorded 2,200 seconds, at most 3.88 busy CPUs, reported CPU temperature
41 to 78.75 °C and peak I/O pressure avg10 of 0.18. No pressure or swap
exclusion fired. There was no evident thermal throttling, but the monitor
did not record clock speeds or throttle events. Short intervals of work
from other containers remain possible.
