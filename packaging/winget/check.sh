#!/bin/bash
# Check rendered winget manifests for the mistakes we can make here, before
# winget-pkgs' validation sees them:
#
#   packaging/winget/check.sh <manifest-dir> [identifier] [files-dir]
#
# - each file is valid against winget's JSON schema 1.28.0, pinned at a
#   microsoft/winget-cli commit (check-jsonschema, pinned, in a throwaway
#   virtualenv);
# - no @PLACEHOLDER@ is left;
# - the three agree on the identifier and version;
# - each InstallerUrl downloads, and its SHA-256 is the manifest's.
# [identifier] is Tabletist.Tabletist unless given. With [files-dir], a file
# is looked for there instead of downloaded: a package no release has yet.
# Needs python3, curl and sha256sum.
set -euo pipefail

dir="$1"
id="${2:-Tabletist.Tabletist}"
files="${3:-}"
schemas=https://raw.githubusercontent.com/microsoft/winget-cli/dafe5e7795c6b36e2a8cea86aa9fddec898df795/schemas/JSON/manifests/v1.28.0
checker_version=0.39.0

for kind in "" .installer .locale.en-US; do
  test -f "$dir/$id$kind.yaml" || { echo "no $id$kind.yaml in $dir" >&2; exit 1; }
done

if grep -n '@[A-Z0-9_]*@' "$dir"/*.yaml; then
  echo "a placeholder is left in the manifests" >&2
  exit 1
fi

if [[ "$id" == Tabletist.Tabletist ]] && ! grep -Fxq "PrivacyUrl: https://tabletist.com/privacy/" "$dir/$id.locale.en-US.yaml"; then
  echo "the app manifest must link to the Tabletist privacy policy" >&2
  exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
python3 -m venv "$work/venv"
"$work/venv/bin/pip" install --quiet --disable-pip-version-check "check-jsonschema==${checker_version}"
check() {
  "$work/venv/bin/check-jsonschema" --schemafile "$schemas/manifest.$1.1.28.0.json" "$2"
}
check version "$dir/$id.yaml"
check installer "$dir/$id.installer.yaml"
check defaultLocale "$dir/$id.locale.en-US.yaml"

# One field's value, the same in all three files.
field() {
  local values
  values="$(sed -n "s/^$1: //p" "$dir"/*.yaml | sort -u)"
  [ -n "$values" ] && [ "$(wc -l <<<"$values")" -eq 1 ] ||
    { echo "the manifests disagree on $1: $values" >&2; exit 1; }
  printf '%s' "$values"
}
[ "$(field PackageIdentifier)" = "$id" ] || { echo "PackageIdentifier is not $id" >&2; exit 1; }
version="$(field PackageVersion)"
field ManifestVersion >/dev/null
echo "$id $version: three manifests, valid against schema 1.28.0"

# Each installer, as winget would download it.
[ "$(grep -c '^  InstallerUrl: ' "$dir/$id.installer.yaml")" -eq 2 ] ||
  { echo "expected two installers in $id.installer.yaml" >&2; exit 1; }
paste -d' ' \
  <(sed -n 's/^  InstallerUrl: //p' "$dir/$id.installer.yaml") \
  <(sed -n 's/^  InstallerSha256: //p' "$dir/$id.installer.yaml") |
while read -r url sha256; do
  [ -n "$sha256" ] || { echo "no InstallerSha256 for $url" >&2; exit 1; }
  if [ -n "$files" ]; then
    cp "$files/${url##*/}" "$work/installer"
  else
    curl --fail --location --retry 3 --silent --show-error "$url" --output "$work/installer"
  fi
  echo "${sha256,,}  $work/installer" | sha256sum --check --strict --quiet
  echo "$url: SHA-256 matches"
  # A portable program is found in its zip by the path the manifest gives.
  if [[ "$url" == *.zip ]]; then
    nested="$(python3 "$(dirname "$0")/nested.py" "$dir/$id.installer.yaml" "$url" "$work/installer")"
    echo "$url: holds $nested"
  fi
done
