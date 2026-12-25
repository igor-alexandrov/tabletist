#!/bin/bash
# Pack the standalone command line, tabletist-cli, for a release.
#
#   packaging/cli/archive.sh <binary> <tag> <target> <out-dir>
#
# Writes <out-dir>/tabletist-cli-<tag>-<target>.tar.gz, or .zip for Windows:
# a folder of the same name holding tabletist-cli (tabletist-cli.exe),
# README-CLI.md, LICENSE and THIRD_PARTY_NOTICES.md. It has no portable
# marker (packaging/tabletist-portable.txt): tabletist-cli has no updater,
# and the app's updater asks a release for its own archive by its exact name
# (tabletist-<tag>-<target>.tar.gz or .zip), never this one. Run from the
# repository's root, on any of the systems; the zip takes Python 3. On macOS
# the program is signed before this (packaging/cli/sign-macos.sh).
set -euo pipefail

binary="$1"
tag="$2"
target="$3"
out="$4"

program=tabletist-cli
kind=tar.gz
case "$target" in
  x86_64-unknown-linux-gnu | aarch64-unknown-linux-gnu) ;;
  x86_64-apple-darwin | aarch64-apple-darwin) ;;
  x86_64-pc-windows-msvc | aarch64-pc-windows-msvc) program=tabletist-cli.exe kind=zip ;;
  *) echo "tabletist-cli is not packaged for $target" >&2; exit 1 ;;
esac
[ -x "$binary" ] || { echo "no program at $binary" >&2; exit 1; }

name="tabletist-cli-${tag}-${target}"
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/$name"
install -m 0755 "$binary" "$work/$name/$program"
install -m 0644 packaging/cli/README-CLI.md LICENSE THIRD_PARTY_NOTICES.md "$work/$name/"

# The same bytes for the same files: names sorted, owners and times fixed,
# no time in the gzip header.
epoch="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 0)}"

if [ "$kind" = zip ]; then
  python=
  for each in python3 python; do
    # Windows has a python3 that only opens its store.
    if "$each" -c 'import zipfile' >/dev/null 2>&1; then python="$each"; break; fi
  done
  [ -n "$python" ] || { echo "packing a zip takes Python 3" >&2; exit 1; }
  "$python" - "$work" "$name" "$program" "$out/$name.zip" "$epoch" <<'PYTHON'
import sys, time, zipfile
from pathlib import Path

work, name, program, out, epoch = sys.argv[1:]
# A zip's times start in 1980.
when = time.gmtime(max(int(epoch), 315532800))[:6]
files = sorted(["LICENSE", "README-CLI.md", "THIRD_PARTY_NOTICES.md", program])
with zipfile.ZipFile(out, "w") as archive:
    for file in files:
        entry = zipfile.ZipInfo(f"{name}/{file}", when)
        entry.create_system = 3
        entry.external_attr = (0o100755 if file == program else 0o100644) << 16
        entry.compress_type = zipfile.ZIP_DEFLATED
        archive.writestr(entry, (Path(work) / name / file).read_bytes(), compresslevel=9)
# What it holds, and nothing else, each file whole.
with zipfile.ZipFile(out) as archive:
    assert archive.testzip() is None
    assert archive.namelist() == [f"{name}/{file}" for file in files], archive.namelist()
PYTHON
  echo "$out/$name.zip"
  exit
fi

if [[ "$(tar --version)" == *'GNU tar'* ]]; then
  tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
    -C "$work" -cf - "$name" | gzip -n -9 > "$out/$name.tar.gz"
else
  # macOS' tar has none of those: the times are set on the files, the names
  # given in order, and no file of extended attributes (._name) is added.
  stamp="$(date -u -r "$epoch" +%Y%m%d%H%M.%S)"
  TZ=UTC touch -t "$stamp" "$work/$name"/* "$work/$name"
  COPYFILE_DISABLE=1 tar --format ustar --uid 0 --gid 0 --uname '' --gname '' -n \
    -C "$work" -cf - "$name" \
    "$name"/{LICENSE,README-CLI.md,THIRD_PARTY_NOTICES.md,"$program"} | gzip -n -9 > "$out/$name.tar.gz"
fi

# What it holds, and nothing else.
listed="$(tar -tzf "$out/$name.tar.gz" | sort)"
expected="$(printf '%s\n' "$name/" "$name/README-CLI.md" "$name/tabletist-cli" \
  "$name/LICENSE" "$name/THIRD_PARTY_NOTICES.md" | sort)"
if [ "$listed" != "$expected" ]; then
  echo "the archive holds:" >&2
  echo "$listed" >&2
  exit 1
fi
echo "$out/$name.tar.gz"
