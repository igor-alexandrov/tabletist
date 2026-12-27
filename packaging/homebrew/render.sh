#!/bin/bash
# Fill a Homebrew formula's template for one release.
#
#   packaging/homebrew/render.sh <template.rb.in> <version> <checksums.txt> [base] > Formula/<name>.rb
#
# <version> has no leading v. Each checksum the template asks for comes from
# the release's checksums.txt (sha256sum format): @SOURCE_SHA256@ is the
# source archive's, @CLI_MACOS_ARM64_SHA256@ and @CLI_MACOS_X86_64_SHA256@
# the standalone command line's archives'. @BASE@ is where releases are
# downloaded from, GitHub unless [base] says (packaging.yml: a file:// URL).
#
# tabletist-formula.rb.in goes to igor-alexandrov/homebrew-tabletist
# (release.yml). The app's cask is Homebrew's own (Casks/t/tabletist.rb in
# Homebrew/homebrew-cask). No job sends tabletist-cli-formula.rb.in anywhere:
# packaging.yml renders it and installs from it.
set -euo pipefail

template="$1"
version="$2"
checksums="$3"
base="${4:-https://github.com/igor-alexandrov/tabletist/releases/download}"

# The checksum of one file of the release.
sum() {
  local name="$1" found
  found="$(awk -v name="$name" '$2 == name || $2 == "*" name { print $1 }' "$checksums")"
  [ -n "$found" ] || { echo "no checksum for $name in $checksums" >&2; exit 1; }
  printf '%s' "$found"
}

# sed would read these three in what it puts in: `&` is the text it found,
# `\` takes the next character as it is, and `|` ends it.
base="$(printf '%s' "$base" | sed 's/[\\&|]/\\&/g')"
fill=(-e "s/@VERSION@/${version}/g" -e "s|@BASE@|${base}|g")
# `ask PLACEHOLDER FILE`: only a template that has it needs the file.
ask() {
  local found
  if grep -q "@$1@" "$template"; then
    found="$(sum "$2")"
    fill+=(-e "s/@$1@/${found}/g")
  fi
}
ask SOURCE_SHA256 "tabletist-v${version}-source.tar.gz"
ask CLI_MACOS_ARM64_SHA256 "tabletist-cli-v${version}-aarch64-apple-darwin.tar.gz"
ask CLI_MACOS_X86_64_SHA256 "tabletist-cli-v${version}-x86_64-apple-darwin.tar.gz"

sed "${fill[@]}" "$template"
