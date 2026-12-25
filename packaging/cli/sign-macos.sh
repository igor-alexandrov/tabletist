#!/bin/bash
# Sign and notarize the standalone command line's macOS programs, on a macOS
# machine. It builds nothing and runs no cargo.
#
#   packaging/cli/sign-macos.sh <binary>...
#
# Set CODESIGN_IDENTITY to sign with a Developer ID (hardened runtime, for
# notarization); otherwise each program gets an ad-hoc signature, which Apple
# Silicon requires before it will start at all. With NOTARY_PROFILE as well
# (a profile saved by `xcrun notarytool store-credentials`, in
# NOTARY_KEYCHAIN when that is set) all of them are notarized, in one
# submission. A ticket cannot be stapled to a bare program: macOS asks Apple
# for it the first time a downloaded copy runs. So nothing later here would
# notice a refused submission, and the status is read: notarytool can wait
# for a refusal and still end with 0.
set -euo pipefail

[ $# -gt 0 ] || { echo "no program to sign" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

for binary in "$@"; do
  # An artifact comes back without its mode.
  chmod 755 "$binary"
  if [ -n "${CODESIGN_IDENTITY:-}" ]; then
    codesign --force --timestamp --options runtime \
      --identifier dev.tabletist.tabletist-cli --sign "$CODESIGN_IDENTITY" "$binary"
  else
    codesign --force --identifier dev.tabletist.tabletist-cli --sign - "$binary"
  fi
  codesign --verify --strict --verbose=2 "$binary"
done

if [ -z "${CODESIGN_IDENTITY:-}" ] || [ -z "${NOTARY_PROFILE:-}" ]; then
  echo "::notice::tabletist-cli is not notarized: it takes a signing identity and the Apple notary secrets."
  exit 0
fi

mkdir "$work/tabletist-cli"
count=0
for binary in "$@"; do
  count=$((count + 1))
  mkdir "$work/tabletist-cli/$count"
  cp "$binary" "$work/tabletist-cli/$count/tabletist-cli"
done
ditto -c -k --keepParent "$work/tabletist-cli" "$work/tabletist-cli.zip"

credentials=(--keychain-profile "$NOTARY_PROFILE")
if [ -n "${NOTARY_KEYCHAIN:-}" ]; then
  credentials+=(--keychain "$NOTARY_KEYCHAIN")
fi
submitted=0
xcrun notarytool submit "$work/tabletist-cli.zip" "${credentials[@]}" --wait \
  --output-format json > "$work/answer.json" || submitted=$?
cat "$work/answer.json"
echo
field() { plutil -extract "$1" raw -o - "$work/answer.json" 2>/dev/null || true; }
if [ "$submitted" -ne 0 ] || [ "$(field status)" != Accepted ]; then
  echo "::error::Apple did not notarize tabletist-cli."
  id="$(field id)"
  if [ -n "$id" ]; then
    xcrun notarytool log "$id" "${credentials[@]}" || true
  fi
  exit 1
fi

# As Gatekeeper asks: Apple's service has a ticket for this very program. It
# can take a moment to say so.
for binary in "$@"; do
  for attempt in 1 2 3 4 5 6; do
    if codesign --verify --strict --check-notarization -R=notarized --verbose=2 "$binary"; then
      continue 2
    fi
    [ "$attempt" = 6 ] || sleep 20
  done
  echo "::error::$binary is not known as notarized."
  exit 1
done
