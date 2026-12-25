#!/bin/bash
# Smoke-test the packaged standalone command line on macOS, as smoke.sh does
# on Linux: install the archive as README-CLI.md says, provision the real
# root with a SQLite Bookshop snapshot, run the commands as an ordinary user
# made for it, install again over it, and uninstall.
#
#   packaging/cli/smoke-macos.sh <tabletist-cli-<tag>-<target>.tar.gz>
#
# For a machine that is thrown away after the job, and no other: it makes a
# user and writes under /Library and /usr/local/bin. It stops where any of
# that is there already, since it is someone's.
set -euo pipefail

if [ "${TABLETIST_STANDALONE_DISPOSABLE:-}" != 1 ] || [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "smoke-macos.sh: only for a disposable CI runner" >&2
  exit 2
fi
if [ "$(uname -s)" != Darwin ]; then
  echo "smoke-macos.sh: only for macOS" >&2
  exit 2
fi

archive="$1"
top="/Library/Application Support/Tabletist"
root="$top/Standalone"
cli=/usr/local/bin/tabletist-cli
user=tabletistsmoke
# Another ordinary user, whom the profile does not name.
other=tabletistother
for there in "$top" "$cli" /usr/local/bin/tabletist; do
  if [ -e "$there" ] || [ -L "$there" ]; then
    echo "smoke-macos.sh: $there is there already" >&2
    exit 2
  fi
done
for name in "$user" "$other"; do
  if id "$name" >/dev/null 2>&1; then
    echo "smoke-macos.sh: there is a user $name already" >&2
    exit 2
  fi
done

failures=0
fail() {
  echo "FAILED: $*" >&2
  failures=$((failures + 1))
}
work="$(mktemp -d)"
cleanup() {
  sudo -n rm -rf "$top" "$work"
  sudo -n rm -f "$cli"
  sudo -n dscl . -delete "/Users/$user" 2>/dev/null || true
  sudo -n dscl . -delete "/Users/$other" 2>/dev/null || true
}
trap cleanup EXIT

echo "== 1. install $archive, from a folder with spaces in its name"
folder="$(basename "$archive" .tar.gz)"
unpacked="$work/a folder with spaces"
mkdir "$unpacked"
tar xzf "$archive" -C "$unpacked"
ls -l "$unpacked/$folder"
[ ! -e "$unpacked/$folder/tabletist-portable.txt" ] || fail "the archive has the app's portable marker"
codesign --verify --strict --verbose=2 "$unpacked/$folder/tabletist-cli" || fail "the program's signature"
"$unpacked/$folder/tabletist-cli" --version
install_it() {
  sudo -n mkdir -p /usr/local/bin
  sudo -n install -m 0755 -o root -g wheel "$unpacked/$folder/tabletist-cli" "$cli"
}
install_it
[ ! -e /usr/local/bin/tabletist ] || fail "something was installed as tabletist"

echo "== 2. the workload's user and another: in staff, not in admin, no password, no home"
# `make_user NAME`: made with the first free id from 751, which is left in
# `made`.
make_user() {
  made=751
  while dscl . -list /Users UniqueID | awk '{print $2}' | grep -x "$made" >/dev/null; do
    made=$((made + 1))
  done
  sudo -n dscl . -create "/Users/$1"
  sudo -n dscl . -create "/Users/$1" UniqueID "$made"
  sudo -n dscl . -create "/Users/$1" PrimaryGroupID 20
  sudo -n dscl . -create "/Users/$1" UserShell /usr/bin/false
  sudo -n dscl . -create "/Users/$1" NFSHomeDirectory /var/empty
  sudo -n dscl . -create "/Users/$1" Password '*'
  sudo -n dscl . -create "/Users/$1" IsHidden 1
  if sudo -n -H -u "$1" -- id -G | tr ' ' '\n' | grep -x 80 >/dev/null; then
    echo "smoke-macos.sh: $1 is an administrator" >&2
    exit 1
  fi
}
make_user "$user"
uid="$made"
make_user "$other"

echo "== 3. the trusted root, a snapshot, a profile and its audit folder"
sudo -n install -d -m 0755 -o root -g wheel "$top" "$root" "$root/profiles" \
  "$root/snapshots" "$root/audit" "$root/audit/ci"
sudo -n install -d -m 0700 -o "$uid" -g wheel "$root/audit/ci/$uid"
sqlite3 "$work/shop.sqlite3" <<'SQL'
PRAGMA journal_mode = DELETE;
CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT NOT NULL, author_id INTEGER);
CREATE TABLE customers (id INTEGER PRIMARY KEY, email TEXT NOT NULL);
INSERT INTO books VALUES (1, 'Notes on the Engine', 1), (2, 'Passages from a Life', 2), (3, 'Sketch of the Engine', 1);
INSERT INTO customers VALUES (1, 'reader@example.com');
SQL
sudo -n install -m 0644 -o root -g wheel "$work/shop.sqlite3" "$root/snapshots/shop.sqlite3"
profile() {
  cat > "$work/ci.toml" <<TOML
version = 1
description = "CI reads of the Bookshop"
allowed_uids = [$1]

[connections.shop]
engine = "sqlite"
access = "read"
path = "$root/snapshots/shop.sqlite3"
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
path = "$root/snapshots/shop.sqlite3"

[[connections.reports.queries]]
name = "titles"
revision = 1
title = "Every title"
sql = "SELECT title FROM books ORDER BY id"
columns = [{ name = "title", kind = "text" }]
TOML
  sudo -n install -m 0644 -o root -g wheel "$work/ci.toml" "$root/profiles/ci.toml.new"
  sudo -n mv "$root/profiles/ci.toml.new" "$root/profiles/ci.toml"
}
profile "$uid"

# `expect CODE TEXT COMMAND...`: COMMAND ends with CODE, and what it writes
# holds TEXT.
expect() {
  local code="$1" text="$2" output status=0
  shift 2
  output="$(cd / && "$@" 2>&1 </dev/null)" || status=$?
  echo "\$ $*"
  head -n 20 <<<"$output"
  echo "exit $status"
  [ "$status" = "$code" ] || fail "$* ended with $status, not $code"
  grep -q -F -- "$text" <<<"$output" || fail "$* did not say $text"
}
ci() { sudo -n -H -u "$user" -- "$cli" --profile ci "$@"; }

answers() {
  expect 0 '"ready":true' ci doctor --format json
  expect 0 '"shop"' ci connections --format json
  expect 0 "Sketch of the Engine" ci run shop books_by_author --param author=1 --format json
  expect 0 "Passages from a Life" ci run reports titles --format csv
  expect 0 "Passages from a Life" ci query shop "SELECT title FROM books WHERE id = ?" --params "[2]" --format json
}
echo "== 4. the examples and refusals, as $user"
answers
expect 5 table_hidden ci query shop "SELECT * FROM customers" --format json
expect 5 operations_only ci query reports "SELECT 1" --format json
expect 2 not_in_standalone ci mcp
expect 3 profile_not_allowed sudo -n -H -u "$other" -- "$cli" --profile ci connections --format json
# A member of admin could replace the folders above the profile: refused on
# the way to it, before whom it names is read. The runner's user is one.
if id -G | tr ' ' '\n' | grep -x 80 >/dev/null; then
  expect 3 profile_untrusted "$cli" --profile ci connections --format json
fi

echo "== 5. revocation, at the next command"
profile 65000
expect 3 profile_not_allowed ci connections --format json
profile "$uid"

echo "== 6. install over it: the profile, policy and log stay"
install_it
answers
sudo -n test -s "$root/audit/ci/$uid/audit.sqlite3" || fail "no audit log"
# pgrep ends with 1 when it finds none.
if pgrep -l -u "$uid"; then fail "a process of $user is left"; fi

echo "== 7. uninstall: the program goes, the administrator's files stay"
sudo -n rm "$cli"
[ ! -e "$cli" ] || fail "still installed"
sudo -n test -f "$root/profiles/ci.toml" || fail "the profile went with the program"
sudo -n test -s "$root/audit/ci/$uid/audit.sqlite3" || fail "the audit log went with the program"

[ "$failures" -eq 0 ] || { echo "smoke test: $failures failures" >&2; exit 1; }
echo "smoke test passed"
