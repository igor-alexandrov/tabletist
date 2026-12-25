#!/bin/bash
# Smoke-test the packaged standalone command line on a clean, minimal Linux
# with no desktop: run as root inside a throwaway container of
# debian:stable-slim (no X11, Wayland, D-Bus, keyring or GUI library).
#
#   podman run --rm -v "$PWD/dist:/dist:ro" -v "$PWD/packaging/cli:/smoke:ro" \
#     docker.io/library/debian:stable-slim \
#     bash /smoke/smoke.sh /dist/tabletist-cli-<tag>-<target>.tar.gz
#
# Root installs the archive and provisions the trusted root, a SQLite
# Bookshop snapshot and the audit folder as the operator workflow on the
# website does (docs/src/content/docs/standalone-command-line.md). Then
# every command runs as the workload's user `ci`, through
# `setpriv --reset-env`, with no display, bus or runtime folder: the
# answers, the refusals and their exit codes, revocation at the next
# command, and under strace no listening socket, no child process and no
# program run but the first. No process is left behind. It needs the
# network only to install strace, sqlite3 and setpriv from Debian.
set -euo pipefail

archive="$1"
failures=0
fail() {
  echo "FAILED: $*" >&2
  failures=$((failures + 1))
}

[ "$(id -u)" = 0 ] || { echo "run it as root in a throwaway container" >&2; exit 1; }
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR

# No desktop here, before and after the tools are installed.
desktop_libraries='libX11\.so|libxcb\.so|libwayland-client\.so|libxkbcommon\.so|libGL\.so|libEGL\.so|libdbus-1\.so|libsecret-1\.so|libgtk-3\.so|libgtk-4\.so'
no_desktop() {
  if ldconfig -p | grep -E "$desktop_libraries"; then
    fail "a desktop library is installed ($1)"
  fi
  if [ -e /run/dbus/system_bus_socket ] || [ -e /var/run/dbus/system_bus_socket ]; then
    fail "a system bus is here ($1)"
  fi
  if grep -l -E '^(dbus-daemon|dbus-broker|gnome-keyring-d|kwalletd[0-9]*)$' /proc/[0-9]*/comm 2>/dev/null; then
    fail "a bus or a keyring runs ($1)"
  fi
}
echo "== a clean system: $(. /etc/os-release && echo "$PRETTY_NAME"), $(uname -m)"
no_desktop "as the image comes"

echo "== tools the test needs (not the program)"
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends strace sqlite3 >/dev/null
command -v setpriv >/dev/null || apt-get install -y -qq --no-install-recommends setpriv >/dev/null
no_desktop "with strace, sqlite3 and setpriv"

work="$(mktemp -d)"
cd "$work"

# 1. Install (CLI only; no GUI libraries needed).
echo "== 1. install $archive"
tar xzf "$archive"
folder="$(basename "$archive" .tar.gz)"
ls -l "$folder"
[ ! -e "$folder/tabletist-portable.txt" ] || fail "the archive has the app's portable marker"
install -m 0755 -o root -g root "$folder/tabletist-cli" /usr/local/bin/
echo "-- ldd"
ldd /usr/local/bin/tabletist-cli

# 2. The workload's user and group, and its uid for the profile.
echo "== 2. the workload's user"
groupadd --system tabletist-ci
useradd --system --gid tabletist-ci --create-home ci
CI_UID="$(id -u ci)"
echo "ci is uid $CI_UID"

# 3. The trusted root, root's alone.
echo "== 3. the trusted root"
install -d -m 0755 -o root -g root /etc/tabletist /etc/tabletist/standalone \
  /etc/tabletist/standalone/profiles /etc/tabletist/standalone/ca
install -d -m 0750 -o root -g tabletist-ci /etc/tabletist/standalone/secrets

# 5. The profile (SQL inline), installed then renamed into place. A SQLite
# snapshot has no secret or CA: steps 4's secret file and 5's CA are a
# server's.
echo "== 5. the profile"
cat > ci.toml <<'TOML'
version = 1
description = "CI reads of the Bookshop"
allowed_uids = [0]

[audit]
days = 30
required = true

[connections.shop]
engine = "sqlite"
access = "read"
path = "/srv/tabletist/snapshots/shop.sqlite3"
rows = 100
hidden = ["customers"]

[[connections.shop.queries]]
name = "books_by_author"
revision = 1
title = "Books by an author"
sql = "SELECT title FROM books WHERE author_id = ? ORDER BY id"
parameters = [{ name = "author", type = "integer" }]
slots = [0]
columns = [{ name = "title", kind = "text" }]

[connections.reports]
engine = "sqlite"
access = "published"
path = "/srv/tabletist/snapshots/shop.sqlite3"

[[connections.reports.queries]]
name = "titles"
revision = 1
title = "Every title"
sql = "SELECT title FROM books ORDER BY id"
columns = [{ name = "title", kind = "text" }]
TOML
sed "s/^allowed_uids = .*/allowed_uids = [$CI_UID]/" ci.toml > ci.toml.ready
install -m 0644 -o root -g root ci.toml.ready /etc/tabletist/standalone/profiles/ci.toml.new
mv /etc/tabletist/standalone/profiles/ci.toml.new /etc/tabletist/standalone/profiles/ci.toml

# 6. A SQLite snapshot (rollback journal, not WAL), root's, readable by the
# workload's group alone.
echo "== 6. the snapshot"
install -d -m 0755 -o root -g root /srv/tabletist /srv/tabletist/snapshots
sqlite3 shop.sqlite3 <<'SQL'
PRAGMA journal_mode = DELETE;
CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT NOT NULL, author_id INTEGER REFERENCES authors(id));
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL);
INSERT INTO authors VALUES (1, 'Ada Byron'), (2, 'Charles Babbage');
INSERT INTO books VALUES (1, 'Notes on the Engine', 1), (2, 'Passages from a Life', 2), (3, 'Sketch of the Engine', 1);
INSERT INTO customers VALUES (1, 'Reader One', 'reader@example.com');
SQL
install -m 0640 -o root -g tabletist-ci shop.sqlite3 /srv/tabletist/snapshots/shop.sqlite3.new
mv /srv/tabletist/snapshots/shop.sqlite3.new /srv/tabletist/snapshots/shop.sqlite3

# 7. The audit folder: root's parents, the workload's own leaf.
echo "== 7. the audit folder"
install -d -m 0755 -o root -g root /var/lib/tabletist /var/lib/tabletist/standalone \
  /var/lib/tabletist/standalone/audit /var/lib/tabletist/standalone/audit/ci
install -d -m 0700 -o ci -g tabletist-ci "/var/lib/tabletist/standalone/audit/ci/$CI_UID"

# As the workload: its own uid and group, its environment reset (no
# display, bus or runtime folder comes through).
as_ci() {
  setpriv --reuid=ci --regid=tabletist-ci --init-groups --reset-env -- "$@"
}
echo "== the workload's environment"
as_ci /usr/bin/env | sort
if as_ci /usr/bin/env | grep -E '^(DISPLAY|WAYLAND_DISPLAY|DBUS_SESSION_BUS_ADDRESS|XDG_RUNTIME_DIR)='; then
  fail "the workload has a display, bus or runtime folder"
fi

# `expect CODE [TEXT] -- COMMAND...`: COMMAND ends with CODE, and what it
# writes holds TEXT.
expect() {
  local code="$1"
  shift
  local text=""
  if [ "$1" != "--" ]; then
    text="$1"
    shift
  fi
  shift
  local output status
  set +e
  output="$("$@" 2>&1 </dev/null)"
  status=$?
  set -e
  echo "\$ $*"
  echo "$output" | head -n 20
  echo "exit $status"
  [ "$status" = "$code" ] || fail "$* ended with $status, not $code"
  if [ -n "$text" ] && ! grep -q -F -- "$text" <<<"$output"; then
    fail "$* did not say $text"
  fi
}

# 8. Check, as the workload, and every example command.
echo "== 8. the operator's check and the examples, as ci"
cli=/usr/local/bin/tabletist-cli
expect 0 "tabletist-cli " -- as_ci "$cli" --version
expect 0 -- as_ci "$cli" --profile ci doctor
expect 0 '"ready":true' -- as_ci "$cli" --profile ci doctor --format json
expect 0 '"shop"' -- as_ci "$cli" --profile ci connections --format json
expect 0 '"titles"' -- as_ci "$cli" --profile ci queries reports --format json
expect 0 '"books_by_author"' -- as_ci "$cli" --profile ci queries shop --format json
expect 0 "Sketch of the Engine" -- as_ci "$cli" --profile ci run shop books_by_author --param author=1 --format json
expect 0 "Passages from a Life" -- as_ci "$cli" --profile ci run reports titles --format csv
expect 0 '"books"' -- as_ci "$cli" --profile ci tables shop --format json
expect 0 '"author_id"' -- as_ci "$cli" --profile ci describe shop books --format json
expect 0 "title" -- as_ci "$cli" --profile ci search shop title --format json
expect 0 "Notes on the Engine" -- as_ci "$cli" --profile ci query shop "SELECT id, title FROM books ORDER BY id" --format csv
expect 0 "Passages from a Life" -- as_ci "$cli" --profile ci query shop "SELECT title FROM books WHERE id = ?" --params "[2]" --format json

echo "== refusals, as ci"
expect 5 "table_hidden" -- as_ci "$cli" --profile ci query shop "SELECT * FROM customers" --format json
expect 5 "operations_only" -- as_ci "$cli" --profile ci query reports "SELECT 1" --format json
expect 2 "not_in_standalone" -- as_ci "$cli" --profile ci propose shop --json-stdin --format json
expect 2 "not_in_standalone" -- as_ci "$cli" --profile ci mcp
expect 2 -- as_ci "$cli" --profile ci
expect 3 "unknown_profile" -- as_ci "$cli" --profile nightly connections --format json
expect 3 "profile_not_allowed" -- "$cli" --profile ci connections --format json

echo "== a server's password file, as ci: doctor opens it as ci, reads none of it"
cat > secret.toml <<'TOML'
version = 1
allowed_uids = [0]

[connections.db]
engine = "postgres"
access = "read"
host = "127.0.0.1"
port = 9
database = "bookshop"
user = "tabletist_ci"
password_file = "secrets/db.password"
tls = "disable"
TOML
sed "s/^allowed_uids = .*/allowed_uids = [$CI_UID]/" secret.toml > secret.toml.ready
install -m 0644 -o root -g root secret.toml.ready /etc/tabletist/standalone/profiles/secret.toml
install -d -m 0755 -o root -g root /var/lib/tabletist/standalone/audit/secret
install -d -m 0700 -o ci -g tabletist-ci "/var/lib/tabletist/standalone/audit/secret/$CI_UID"
secret=/etc/tabletist/standalone/secrets/db.password
# Root's alone (root:root 0600): ci cannot open it.
install -m 0600 -o root -g root /dev/null "$secret"
printf '%s' 'smoke-only-not-a-password' > "$secret"
expect 3 "cannot be read" -- as_ci "$cli" --profile secret doctor --format json
expect 9 "cannot be read" -- as_ci "$cli" --profile secret query db "SELECT 1" --format json
# The workload's group may read it, and it is empty.
install -m 0640 -o root -g tabletist-ci /dev/null "$secret"
expect 3 "is empty" -- as_ci "$cli" --profile secret doctor --format json
# The workload's group may read it, and it holds a password: ready.
printf '%s' 'smoke-only-not-a-password' > "$secret"
expect 0 '"ready":true' -- as_ci "$cli" --profile secret doctor --format json
if as_ci "$cli" --profile secret doctor --format json 2>&1 | grep -q -F 'smoke-only-not-a-password'; then
  fail "doctor said the password"
fi

echo "== revocation, at the next command"
sed "s/^allowed_uids = .*/allowed_uids = [65000]/" ci.toml > revoked.toml
install -m 0644 -o root -g root revoked.toml /etc/tabletist/standalone/profiles/ci.toml.new
mv /etc/tabletist/standalone/profiles/ci.toml.new /etc/tabletist/standalone/profiles/ci.toml
expect 3 "profile_not_allowed" -- as_ci "$cli" --profile ci connections --format json
install -m 0644 -o root -g root ci.toml.ready /etc/tabletist/standalone/profiles/ci.toml.new
mv /etc/tabletist/standalone/profiles/ci.toml.new /etc/tabletist/standalone/profiles/ci.toml
expect 0 '"shop"' -- as_ci "$cli" --profile ci connections --format json

echo "== under strace: no listener, no child, no other program"
for ask in "doctor" "connections --format json" \
  "run shop books_by_author --param author=1 --format json" \
  "query shop SELECT_TITLES --format csv"; do
  trace="$(mktemp)"
  chmod 0666 "$trace"
  # shellcheck disable=SC2086 # the words are the command's
  set -- $ask
  arguments=()
  for word in "$@"; do
    if [ "$word" = SELECT_TITLES ]; then
      arguments+=("SELECT title FROM books ORDER BY id")
    else
      arguments+=("$word")
    fi
  done
  as_ci strace -f -qq -o "$trace" -e trace=bind,listen,accept,accept4,clone,clone3,fork,vfork,execve \
    "$cli" --profile ci "${arguments[@]}" >/dev/null
  echo "-- $ask"
  cat "$trace"
  execs="$(grep -c 'execve(' "$trace" || true)"
  [ "$execs" = 1 ] || fail "$ask ran $execs programs"
  if grep -E 'listen\(|accept4?\(|bind\(' "$trace"; then
    fail "$ask bound or listened on a socket"
  fi
  if grep -E '(^|[^a-z_])(v?fork)\(' "$trace"; then
    fail "$ask forked"
  fi
  if grep -E 'clone3?\(' "$trace" | grep -v CLONE_THREAD; then
    fail "$ask started a process, not a thread"
  fi
  rm -f "$trace"
done

echo "== nothing left running as ci"
left=""
for status in /proc/[0-9]*/status; do
  uid="$(awk '/^Uid:/ {print $2}' "$status" 2>/dev/null || true)"
  if [ "$uid" = "$CI_UID" ]; then
    left="$left $(awk '/^Name:/ {print $2}' "$status")"
  fi
done
[ -z "$left" ] || fail "processes of ci are left:$left"

echo "== the audit log"
audit="/var/lib/tabletist/standalone/audit/ci/$CI_UID"
ls -la "$audit"
stat -c '%a %U:%G %h %n' "$audit/audit.sqlite3"
[ "$(stat -c '%a %U %h' "$audit/audit.sqlite3")" = "600 ci 1" ] || fail "the audit log is not ci's alone"
calls="$(sqlite3 "file:$audit/audit.sqlite3?immutable=1" 'SELECT count(*) FROM calls')"
echo "$calls calls logged"
[ "$calls" -ge 10 ] || fail "only $calls calls logged"

if [ "$failures" -ne 0 ]; then
  echo "smoke test: $failures failures" >&2
  exit 1
fi
echo "smoke test passed"
