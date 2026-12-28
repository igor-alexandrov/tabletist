#!/bin/bash
# Login start on Linux with a real systemd user manager
# (crates/tabletist-core/tests/startup_native.rs):
#
#   packaging/ci/startup-linux.sh <startup_native test program>
#
# For a machine that is thrown away after the job, and no other: it makes a
# user, whose home has all of it, and a drop-in under /run for that user's
# manager, which it restarts. The program that is started is a stand-in, which
# only writes down that it was.
set -euo pipefail

if [ "${TABLETIST_STARTUP_DISPOSABLE:-}" != 1 ] || [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "startup-linux.sh: only for a disposable CI runner" >&2
  exit 2
fi
if [ "$(uname -s)" != Linux ] || [ ! -d /run/systemd/system ]; then
  echo "startup-linux.sh: only for Linux with systemd" >&2
  exit 2
fi
tests=${1:?usage: startup-linux.sh <startup_native test program>}
user=tabletiststartup
if id "$user" >/dev/null 2>&1 || [ -e "/home/$user" ]; then
  echo "startup-linux.sh: $user or its home is there already" >&2
  exit 2
fi

cleanup() {
  code=$?
  if [ "$code" != 0 ]; then diagnose || true; fi
  sudo -n systemctl stop "user@$uid.service" 2>/dev/null || true
  # The file this script wrote, and its folder where it made that: never
  # what is beside it.
  if [ -n "$wrote" ]; then
    sudo -n rm -f "$conf"
    if [ -n "$made" ]; then sudo -n rmdir "$drop" 2>/dev/null || true; fi
    sudo -n systemctl daemon-reload || true
  fi
  sudo -n userdel -r "$user" 2>/dev/null || true
  exit "$code"
}
sudo -n useradd --create-home --shell /bin/sh "$user"
uid=$(id -u "$user")
home=$(getent passwd "$user" | cut -d: -f6)
drop="/run/systemd/system/user@$uid.service.d"
conf="$drop/tabletist-startup.conf"
own="$home/.config/environment.d/zz-tabletist-startup.conf"
unit=dev.tabletist.Tabletist.service
made='' wrote=''
trap cleanup EXIT
if sudo -n test -e "$conf" || sudo -n test -L "$conf"; then
  echo "startup-linux.sh: $conf is there already" >&2
  exit 2
fi

# In its home, which nobody else may write: a runner's /opt is everybody's,
# and a program there is refused.
top="$home/tabletist startup"
# A name with what systemd would read as its own.
folder="$top/100% \$HOME é"
program="$folder/tabletist"
sudo -n mkdir -p "$folder"
sudo -n install -m 755 "$tests" "$top/tests"
sudo -n tee "$program" >/dev/null <<'PROGRAM'
#!/bin/sh
printf '%s\n' "$@" >"$HOME/started"
exec sleep 600
PROGRAM
sudo -n chmod 755 "$top" "$folder" "$program"

as_user() {
  sudo -n -u "$user" env -i HOME="$home" PATH=/usr/bin:/bin LANG=C.UTF-8 \
    XDG_RUNTIME_DIR="/run/user/$uid" "$@"
}
phase() {
  as_user GITHUB_ACTIONS=true TABLETIST_STARTUP_DISPOSABLE=1 TABLETIST_STARTUP_PHASE="$1" \
    TABLETIST_STARTUP_PROGRAM="$program" "$top/tests" --nocapture
}
pid() { as_user systemctl --user show --property=MainPID --value "$unit"; }
wait_for() {
  for _ in $(seq 100); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 0.2
  done
  echo "startup-linux.sh: waited in vain for: $*" >&2
  return 1
}

# The manager's folders, and nothing else of its environment.
folders() {
  as_user systemctl --user show-environment | grep -E '^(HOME|XDG_(CONFIG|STATE)_HOME)=' || true
}
# Where those come from: these names alone, of files that all may read, of the
# manager's process and of the manager.
diagnose() {
  local names='^(HOME|XDG_(CONFIG|STATE)_HOME)=' manager
  echo "--- startup-linux.sh: what sets the folders of $user" >&2
  sudo -n grep -HsE "$names" /etc/environment /etc/environment.d/*.conf /run/environment.d/*.conf \
    /usr/local/lib/environment.d/*.conf /usr/lib/environment.d/*.conf "$own" >&2 || true
  manager=$(systemctl show --property=MainPID --value "user@$uid.service")
  if [ "${manager:-0}" != 0 ]; then
    echo "started with:" >&2
    sudo -n cat "/proc/$manager/environ" | tr '\0' '\n' | grep -E "$names" >&2 || true
    echo "says:" >&2
    folders >&2
    as_user systemctl --user show --property=LoadState,ActiveState,FragmentPath "$unit" >&2 || true
    as_user systemctl --user show --property=ActiveState default.target >&2 || true
  fi
}
# A manager that is up, whose folders are this user's own.
manager_is_ready() {
  wait_for as_user systemctl --user is-active default.target
  folders
  if ! folders | grep -qxF "HOME=$home" || ! folders | grep -qxF "XDG_CONFIG_HOME=$home/.config"; then
    echo "startup-linux.sh: the manager of $user has other folders" >&2
    return 1
  fi
}

# A runner's /etc/environment sets XDG_CONFIG_HOME for everybody, to the
# runner's own folder. An entry is refused there, and rightly. A manager gets
# that file twice: through PAM as its process starts, by which it looks for
# units, and then from its own generator (environment.d), which sets what the
# units get. So PAM's is taken away by a drop-in for this user's manager, and
# the generator's is set right by a file in this user's home, which is read
# last by its name. Both hold for each new manager.
as_user mkdir -p "${own%/*}"
printf 'XDG_CONFIG_HOME=%s\n' "$home/.config" | as_user tee "$own" >/dev/null
if ! sudo -n test -d "$drop"; then
  sudo -n mkdir -p "$drop"
  made=1
fi
wrote=1
printf '[Service]\nUnsetEnvironment=XDG_CONFIG_HOME\n' |
  sudo -n tee "$conf" >/dev/null
sudo -n systemctl daemon-reload

# Its manager alone, with no login and nothing that keeps one for it.
sudo -n systemctl start "user@$uid.service"
manager_is_ready

phase on
# Its home is its own to read.
if sudo -n test -e "$home/started"; then echo "turning it on started it" >&2; exit 1; fi
as_user systemd-analyze --user --man=no verify "$home/.config/systemd/user/$unit"

# What a new login does: a new manager, which reaches default.target.
sudo -n systemctl restart "user@$uid.service"
manager_is_ready
wait_for sudo -n test -s "$home/started"
sudo -n cat "$home/started" | diff - <(printf 'serve\n--at-login\n')
before=$(pid)
[ "$before" != 0 ] || { echo "the service does not run" >&2; exit 1; }
# Of this user's own unit, and by that target alone.
[ "$(as_user systemctl --user show --property=FragmentPath --value "$unit")" = "$home/.config/systemd/user/$unit" ] ||
  { echo "it runs from another unit" >&2; exit 1; }
[ "$(as_user systemctl --user show --property=WantedBy --value "$unit")" = default.target ] ||
  { echo "something else starts it" >&2; exit 1; }

phase off
[ "$(pid)" = "$before" ] || { echo "turning it off ended it" >&2; exit 1; }
sudo -n kill -0 "$before"
sudo -n rm "$home/started"
sudo -n systemctl restart "user@$uid.service"
# Whatever that target starts was started before it is reached.
manager_is_ready
[ "$(pid)" = 0 ] || { echo "it still starts" >&2; exit 1; }
if sudo -n test -e "$home/started"; then echo "it still starts" >&2; exit 1; fi
echo 'startup: turned on, started at login, turned off and removed'
