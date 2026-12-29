#!/bin/bash
# Login start on macOS with a real launchd
# (crates/tabletist-core/tests/startup_native.rs):
#
#   packaging/ci/startup-macos.sh <startup_native test program>
#
# For a machine that is thrown away after the job, and no other: it writes
# this user's own LaunchAgents and tells their launchd to take one up. A
# runner cannot log out, so that is the login here: `launchctl bootstrap` of
# the file, which Tabletist itself never runs. The program that is started is
# a stand-in, which only writes down that it was.
set -euo pipefail

if [ "${TABLETIST_STARTUP_DISPOSABLE:-}" != 1 ] || [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "startup-macos.sh: only for a disposable CI runner" >&2
  exit 2
fi
if [ "$(uname -s)" != Darwin ]; then
  echo "startup-macos.sh: only for macOS" >&2
  exit 2
fi
tests=${1:?usage: startup-macos.sh <startup_native test program>}
label=dev.tabletist.Tabletist.service
domain="gui/$(id -u)"
plist="$HOME/Library/LaunchAgents/$label.plist"
state="$HOME/Library/Application Support/dev.tabletist.Tabletist"
top="$HOME/tabletist startup"
for there in "$plist" "$state" "$top"; do
  if [ -e "$there" ] || [ -L "$there" ]; then
    echo "startup-macos.sh: $there is there already" >&2
    exit 2
  fi
done
# The session of a person at the screen, which the agent is for.
launchctl print "$domain" >/dev/null || {
  echo "startup-macos.sh: nobody is logged in at the screen" >&2
  exit 1
}

cleanup() {
  launchctl bootout "$domain/$label" 2>/dev/null || true
  launchctl enable "$domain/$label" 2>/dev/null || true
  rm -rf "$plist" "$state" "$top"
}
trap cleanup EXIT

# A name with what XML would read as its own.
folder="$top/100% \$HOME é & <1>"
program="$folder/tabletist"
started="$top/started"
mkdir -p "$folder"
cat >"$program" <<'PROGRAM'
#!/bin/sh
printf '%s\n' "$@" >"$HOME/tabletist startup/started"
exec sleep 600
PROGRAM
chmod 755 "$top" "$folder" "$program"

phase() {
  TABLETIST_STARTUP_PHASE="$1" TABLETIST_STARTUP_PROGRAM="$program" "$tests" --nocapture
}
pid() { launchctl print "$domain/$label" | sed -n 's/^[[:space:]]*pid = //p'; }

phase on
plutil -lint "$plist"
[ "$(plutil -extract ProgramArguments.0 raw -o - "$plist")" = "$program" ]
sleep 3
if [ -e "$started" ]; then echo "turning it on started it" >&2; exit 1; fi

launchctl bootstrap "$domain" "$plist"
for _ in $(seq 100); do
  if [ -s "$started" ]; then break; fi
  sleep 0.2
done
diff "$started" <(printf 'serve\n--at-login\n')
before=$(pid)
[ -n "$before" ] || { echo "the service does not run" >&2; exit 1; }
phase look

launchctl disable "$domain/$label"
launchctl print-disabled "$domain" | grep -F "$label"
phase blocked
launchctl enable "$domain/$label"
launchctl print-disabled "$domain" | grep -F "$label"

phase off
[ "$(pid)" = "$before" ] || { echo "turning it off ended it" >&2; exit 1; }
kill -0 "$before"
if [ -e "$plist" ]; then echo "it would start at the next login" >&2; exit 1; fi
echo 'startup: turned on, started by launchd, blocked, turned off and removed'
