#!/bin/bash
# Fill the Homebrew formula's template for one release.
#
#   packaging/homebrew/render.sh <tabletist-formula.rb.in> <version> <checksums.txt> > Formula/tabletist.rb
#
# <version> has no leading v. The checksum comes from the release's
# checksums.txt (sha256sum format): @SOURCE_SHA256@ is the source archive's.
# The formula goes to igor-alexandrov/homebrew-tabletist. The app's cask is
# Homebrew's own (Casks/t/tabletist.rb in Homebrew/homebrew-cask).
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
