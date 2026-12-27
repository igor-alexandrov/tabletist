#!/bin/bash
# Fill the winget manifests' templates for one release.
#
#   packaging/winget/render.sh <version> <checksums.txt> <output-dir> [app|cli]
#
# Writes Tabletist.Tabletist.yaml, .installer.yaml and .locale.en-US.yaml
# into <output-dir>, as microsoft/winget-pkgs keeps them in
# manifests/t/Tabletist/Tabletist/<version>/. <version> has no leading v; the
# installers' checksums come from the release's checksums.txt (sha256sum
# format). These are for the package's first submission and a re-submission
# by hand: release.yml submits each later version with komac (komac.sh),
# which starts from the version before it in winget-pkgs.
#
# With `cli`, the standalone command line's: Tabletist.TabletistCLI, a
# portable program in a zip, from the templates in cli/. No job submits it.
set -euo pipefail

version="$1"
checksums="$2"
output="$3"
package="${4:-app}"
here="$(cd "$(dirname "$0")" && pwd)"

# The checksum of one file of the release, in capitals as winget-pkgs has them.
sum() {
  local name="$1" found
  found="$(awk -v name="$name" '$2 == name || $2 == "*" name { print $1 }' "$checksums")"
  [ -n "$found" ] || { echo "no checksum for $name in $checksums" >&2; exit 1; }
  printf '%s' "$found" | tr 'a-f' 'A-F'
}

case "$package" in
  app) templates="$here" program=tabletist ending=-setup.exe ;;
  cli) templates="$here/cli" program=tabletist-cli ending=.zip ;;
  *) echo "no package $package: app or cli" >&2; exit 1 ;;
esac
x64="$(sum "${program}-v${version}-x86_64-pc-windows-msvc${ending}")"
arm64="$(sum "${program}-v${version}-aarch64-pc-windows-msvc${ending}")"

mkdir -p "$output"
for template in "$templates"/*.yaml.in; do
  sed -e "s/@VERSION@/${version}/g" -e "s/@X64_SHA256@/${x64}/g" -e "s/@ARM64_SHA256@/${arm64}/g" \
    "$template" > "$output/$(basename "$template" .in)"
done
