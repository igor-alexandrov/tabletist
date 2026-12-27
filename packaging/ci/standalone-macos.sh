#!/bin/bash
# Standalone mode as it is installed on macOS: the real root under
# /Library/Application Support, held by root, and an ordinary user, for
# tests/standalone_native.rs of both programs.
#
# For a machine that is thrown away after the job, and no other: it makes a
# user, writes under /Library and changes a system folder's mode for one
# test. It stops where Tabletist's folder is there already, since that one
# is someone's.
set -euo pipefail

if [ "${TABLETIST_STANDALONE_DISPOSABLE:-}" != 1 ] || [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "standalone-macos.sh: only for a disposable CI runner" >&2
  exit 2
fi
if [ "$(uname -s)" != Darwin ]; then
  echo "standalone-macos.sh: only for macOS" >&2
  exit 2
fi

top="/Library/Application Support/Tabletist"
user=tabletistci
if [ -e "$top" ] || [ -L "$top" ]; then
  echo "standalone-macos.sh: $top is there already" >&2
  exit 2
fi
if id "$user" >/dev/null 2>&1; then
  echo "standalone-macos.sh: there is a user $user already" >&2
  exit 2
fi

echo "--- The system's folders as they come"
sw_vers
uname -m
ls -lden / /Library "/Library/Application Support" /private /private/var
mount | head -n 5

dir="$(mktemp -d /private/var/tmp/tabletist-native.XXXXXX)"
chmod 755 "$dir"
cleanup() {
  sudo -n rm -rf "$top" "$dir"
  sudo -n dscl . -delete "/Users/$user" 2>/dev/null || true
}
trap cleanup EXIT

# An ordinary user: in staff and not in admin, with no password, so nobody
# signs in as it, and no home.
uid=701
while dscl . -list /Users UniqueID | awk '{print $2}' | grep -qx "$uid"; do
  uid=$((uid + 1))
done
sudo -n dscl . -create "/Users/$user"
sudo -n dscl . -create "/Users/$user" UniqueID "$uid"
sudo -n dscl . -create "/Users/$user" PrimaryGroupID 20
sudo -n dscl . -create "/Users/$user" UserShell /usr/bin/false
sudo -n dscl . -create "/Users/$user" NFSHomeDirectory /var/empty
sudo -n dscl . -create "/Users/$user" Password '*'
sudo -n dscl . -create "/Users/$user" IsHidden 1
sudo -n -H -u "$user" -- id
if sudo -n -H -u "$user" -- id -G | tr ' ' '\n' | grep -qx 80; then
  echo "standalone-macos.sh: $user is an administrator" >&2
  exit 1
fi

sudo -n mkdir "$top"
sudo -n chown 0:0 "$top"
sudo -n chmod 755 "$top"
sudo -n touch "$top/.disposable-ci-runner"

export TABLETIST_NATIVE_WORKLOAD="$user" TABLETIST_NATIVE_DIR="$dir"
export TABLETIST_STANDALONE_REQUIRED=1
cargo test --locked --config .github/ci-tests.toml -p tabletist -p tabletist-cli --test standalone_native --no-fail-fast
