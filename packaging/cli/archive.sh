#!/bin/bash
# Pack the standalone command line, tabletist-cli, for a Linux release.
#
#   packaging/cli/archive.sh <binary> <tag> <target> <out-dir>
#
# Writes <out-dir>/tabletist-cli-<tag>-<target>.tar.gz, a folder of the
# same name holding tabletist-cli, README-CLI.md,
# LICENSE and THIRD_PARTY_NOTICES.md. It has no portable marker
# (packaging/tabletist-portable.txt): tabletist-cli has no updater, and the
# app's updater asks a release for its own archive by its exact name
# (tabletist-<tag>-<target>.tar.gz), never this one. Run from the
# repository's root.
set -euo pipefail

binary="$1"
tag="$2"
target="$3"
out="$4"

case "$target" in
  *-linux-gnu) ;;
  *) echo "tabletist-cli is packaged for Linux only, not $target" >&2; exit 1 ;;
esac
[ -x "$binary" ] || { echo "no program at $binary" >&2; exit 1; }

name="tabletist-cli-${tag}-${target}"
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/$name"
install -m 0755 "$binary" "$work/$name/tabletist-cli"
install -m 0644 packaging/cli/README-CLI.md LICENSE THIRD_PARTY_NOTICES.md "$work/$name/"

# The same bytes for the same files: names sorted, owners and times fixed,
# no time in the gzip header.
epoch="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 0)}"
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
  -C "$work" -cf - "$name" | gzip -n -9 > "$out/$name.tar.gz"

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
