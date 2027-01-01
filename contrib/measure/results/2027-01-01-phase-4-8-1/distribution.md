# Release sizes

The desktop and CLI downloads are separate. Sizes here are decimal MB.
[The asset inventory](assets.json) gives exact bytes, GitHub digests and
the main executable's uncompressed size for ZIP and binary tar archives.
The installer, DMG and AppImage entries are download sizes only. We did
not run them or measure installed filesystem use.

| Published file | 0.11.2 | 2026.12.2 | 2026.12.3 | Change from first available |
| --- | ---: | ---: | ---: | ---: |
| Linux x64 tar.gz | 45.20 | 47.65 | 47.70 | +2.50 (+5.5%) |
| Linux arm64 tar.gz | 41.68 | 44.40 | 44.39 | +2.71 (+6.5%) |
| Linux x64 AppImage | 41.77 | 44.12 | 44.19 | +2.41 (+5.8%) |
| Linux arm64 AppImage | 38.49 | 41.11 | 41.07 | +2.58 (+6.7%) |
| Universal macOS DMG | 84.65 | 90.21 | 90.22 | +5.57 (+6.6%) |
| Windows x64 ZIP | 32.95 | 59.91 | 59.96 | +27.01 (+82.0%) |
| Windows arm64 ZIP | 32.08 | 58.85 | 58.85 | +26.77 (+83.4%) |
| Windows x64 setup | 24.76 | 42.91 | 42.96 | +18.19 (+73.5%) |
| CLI Linux x64 tar.gz | n/a | 29.20 | 29.20 | +0.004 (+0.01%) |
| CLI Linux arm64 tar.gz | n/a | 27.06 | 27.05 | −0.012 (−0.05%) |
| CLI macOS x64 tar.gz | n/a | 26.71 | 26.70 | −0.001 (under 0.01%) |
| CLI Windows x64 ZIP | n/a | 21.79 | 21.80 | +0.011 (+0.05%) |

## Windows download growth (P2, high confidence)

Commit `f7beb7cb` added the console program so shells can wait for commands
and read output while the desktop remains a GUI program. In the x64 ZIP,
`unzip -lv` shows the following compressed bytes.

| Member | 0.11.2 | 2026.12.2 | 2026.12.3 |
| --- | ---: | ---: | ---: |
| tabletist.exe | 32,941,370 | 35,508,749 | 35,535,355 |
| tabletist.com | absent | 24,397,260 | 24,416,239 |

The console program explains 90.4% of the increase. Its 66,777,088
uncompressed bytes bring the two executables to 159,315,456 bytes.
On arm64 the extra program contributes 24,257,827 compressed bytes.
This is a download and disk cost paid on installation and update. No
Windows runtime inference follows. The installer bundles the same second
program, but its compression was not decomposed.

First measure a shared-code or smaller console build in a packaging
experiment. The console member's compressed size is an upper bound on
savings. Complexity and compatibility risk are high. Preserve console
resolution, redirected streams, exit codes and GUI startup. A Windows
test must exercise each before considering a change.

## Other sizes

The other desktop downloads also pass the 5% investigation threshold.
The official x64 Linux executable itself grew only from 116,894,840 to
117,870,528 bytes (+0.83%). Changing code and compression can affect
download size differently. The increase predates 2026.12.3, whose SSH
dependency update moved the x64 archive by only 51,605 bytes. The CLI
expansion is a plausible contributor. No individual dependency has been
isolated. Treat these as P2 download costs with high confidence in size,
low confidence in attribution. Compare section and compressed sizes with
the release toolchain before changing dependencies (moderate effort,
low risk for analysis). Do not assume an unpacked byte saved is a byte
saved on the wire.

The [local manifest](manifest.json) records the host library dependencies
from `ldd` and the locally stripped Linux executables in bytes. These
are separate builds. There is no published archive for the pinned main.

| Local x64 | 0.11.2 | 2026.12.2 | 2026.12.3 | Main |
| --- | ---: | ---: | ---: | ---: |
| Desktop | 121551424 | 122497544 | 122530696 | 122785032 |
| Standalone | n/a | 81524032 | 81530816 | 81758912 |

To verify, use `gh release view TAG --repo tabletist/tabletist --json assets`,
then `python3 contrib/measure/measure.py sizes TAG`. For member contributions,
download the ZIP with `gh release download TAG --repo tabletist/tabletist -p '*windows-msvc.zip'`
in an empty folder, compare its SHA-256 with the inventory and run
`unzip -lv FILE.zip`. Only the binary tar and ZIP files were downloaded
and hash-checked here. The other sizes come from release metadata.
