#!/bin/bash
# Runs a command as uid 1000 in a user and mount namespace whose root is a
# folder of ours, where its files are root's: standalone mode trusts its fixed
# paths there, as in crates/tabletist-cli/tests/standalone/jail.rs.
#
#   standalone-jail.sh --make PARENT          a new TREE in PARENT, printed
#   standalone-jail.sh [--net] TREE PROGRAMS command...
#   standalone-jail.sh --remove TREE
#
#   TREE      put profiles in etc/tabletist/standalone/profiles, databases in
#             srv/tabletist/snapshots and anything else beside, before the run.
#             Files no one but their owner may write (modes 0644 and 0755).
#             The audit logs and /tmp are the run's own, in memory: a run
#             leaves nothing in TREE, which can be used again.
#   PROGRAMS  a folder seen read-only at /app (tabletist, tabletist-cli, ...).
#   --net     keep the network, for a database server. Without it there is none.
set -euo pipefail
map=(--user --map-auto --map-root-user)
marker=.tabletist-audit-jail

# The canonical path of a TREE that --make made, or a refusal.
ours() {
  local tree
  tree=$(realpath -e -- "$1") || exit 2
  if [[ "${tree##*/}" != audit-jail-* || -L "$1" || ! -d "$tree" || ! -O "$tree" \
     || -L "$tree/$marker" || ! -f "$tree/$marker" || ! -O "$tree/$marker" ]]; then
    echo "not a folder that standalone-jail.sh --make made: $1" >&2
    exit 2
  fi
  printf '%s' "$tree"
}

case "${1:-}" in
--make)
  tree=$(mktemp -d -p "$(realpath -e -- "$2")" audit-jail-XXXXXXXX)
  touch "$tree/$marker"
  echo "$tree"
  exit ;;
--remove)
  tree=$(ours "$2")
  exec unshare "${map[@]}" -- rm -rf --one-file-system -- "$tree" ;;
esac
net=(--net); if [ "${1:-}" = --net ]; then net=(); shift; fi
tree=$(ours "$1"); programs=$(realpath -e -- "$2"); shift 2
umask 022
chmod 755 "$tree"
mkdir -p "$tree"/{usr,proc,dev,tmp,app,etc/tabletist/standalone/profiles,srv/tabletist/snapshots,var/lib/tabletist/standalone/audit}
for name in bin lib lib64 sbin; do
  [ -L "$tree/$name" ] || ln -s "$(readlink "/$name")" "$tree/$name"
done
for device in null urandom zero; do touch "$tree/dev/$device"; done
exec env -i PATH=/usr/bin TREE="$tree" PROGRAMS="$programs" \
  unshare "${map[@]}" --mount --pid --fork --kill-child "${net[@]}" -- sh -c '
set -e
mount -t tmpfs -o mode=1777 tmpfs "$TREE/tmp"
mount -t tmpfs -o mode=755 tmpfs "$TREE/var/lib/tabletist/standalone/audit"
for profile in "$TREE"/etc/tabletist/standalone/profiles/*.toml; do
  name=$(basename "$profile" .toml)
  mkdir -p "$TREE/var/lib/tabletist/standalone/audit/$name/1000"
  chown 1000:1000 "$TREE/var/lib/tabletist/standalone/audit/$name/1000"
  chmod 700 "$TREE/var/lib/tabletist/standalone/audit/$name/1000"
done
mount --rbind /usr "$TREE/usr"
mount -o bind,ro "$PROGRAMS" "$TREE/app"
mount -t proc proc "$TREE/proc"
for device in null urandom zero; do mount --bind "/dev/$device" "$TREE/dev/$device"; done
exec env -u TREE -u PROGRAMS HOME=/tmp LC_ALL=C.UTF-8 \
  chroot --userspec=1000:1000 "$TREE" "$@"' sh "$@"
