#!/bin/bash
# Fill the rpm spec's template for one release.
#
#   packaging/rpm/render.sh <tabletist.spec.in> <version> <checksums.txt> > tabletist.spec
#
# <version> has no leading v, and no -rc: rpm versions have no dash, and
# release.yml builds stable tags only. The checksum comes from the release's
# checksums.txt (sha256sum format): @SOURCE_SHA256@ is the source archive's,
# which %prep checks before unpacking it. release.yml submits the result to
# Fedora COPR.
set -euo pipefail

template="$1"
version="$2"
checksums="$3"

# The checksum of one file of the release.
sum() {
  local name="$1" found
  found="$(awk -v name="$name" '$2 == name || $2 == "*" name { print $1 }' "$checksums")"
  [ -n "$found" ] || { echo "no checksum for $name in $checksums" >&2; exit 1; }
  printf '%s' "$found"
}

source="$(sum "tabletist-v${version}-source.tar.gz")"

sed -e "s/@VERSION@/${version}/g" -e "s/@SOURCE_SHA256@/${source}/g" "$template"
