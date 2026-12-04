#!/bin/bash
# Fill the winget manifests' templates for one release.
#
#   packaging/winget/render.sh <version> <checksums.txt> <output-dir>
#
# Writes Tabletist.Tabletist.yaml, .installer.yaml and .locale.en-US.yaml
# into <output-dir>, as microsoft/winget-pkgs keeps them in
# manifests/t/Tabletist/Tabletist/<version>/. <version> has no leading v; the
# installers' checksums come from the release's checksums.txt (sha256sum
# format). These are for the package's first submission and a re-submission
# by hand: release.yml submits each later version with komac (komac.sh),
# which starts from the version before it in winget-pkgs.
set -euo pipefail

version="$1"
checksums="$2"
output="$3"
here="$(cd "$(dirname "$0")" && pwd)"

# The checksum of one file of the release, in capitals as winget-pkgs has them.
sum() {
  local name="$1" found
  found="$(awk -v name="$name" '$2 == name || $2 == "*" name { print $1 }' "$checksums")"
  [ -n "$found" ] || { echo "no checksum for $name in $checksums" >&2; exit 1; }
  printf '%s' "$found" | tr 'a-f' 'A-F'
}

x64="$(sum "tabletist-v${version}-x86_64-pc-windows-msvc-setup.exe")"
arm64="$(sum "tabletist-v${version}-aarch64-pc-windows-msvc-setup.exe")"

mkdir -p "$output"
for template in "$here"/*.yaml.in; do
  sed -e "s/@VERSION@/${version}/g" -e "s/@X64_SHA256@/${x64}/g" -e "s/@ARM64_SHA256@/${arm64}/g" \
    "$template" > "$output/$(basename "$template" .in)"
done
