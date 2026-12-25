#!/bin/bash
# Check the standalone command line as it is built for a release, before it
# is packed: its packages, and the libraries it loads.
#
#   packaging/cli/check.sh <binary>
#
# 1. `cargo tree` of tabletist-cli's normal dependencies reaches none of the
#    desktop's packages (the window, the keyring, the session bus, MCP, the
#    updater). crates/tabletist-cli/tests/graph.rs holds the same list
#    against `cargo metadata`; this repeats it on what the release builds.
# 2. `readelf -d` needs only the C library, libm, libgcc_s, libstdc++ (the
#    bundled DuckDB is C++) and the loader, with no RPATH or RUNPATH, and
#    `ldd` resolves nothing else.
# 3. `--version` names the program and the workspace's version.
#
# Run from the repository's root, with cargo on the PATH.
set -euo pipefail

binary="$1"
[ -x "$binary" ] || { echo "no program at $binary" >&2; exit 1; }
failed=0

echo "== cargo tree -p tabletist-cli -e normal"
tree="$(cargo tree --locked -p tabletist-cli -e normal --prefix none --format '{p}' | awk '{print $1}' | sort -u)"
echo "$(echo "$tree" | wc -l) packages"
# security-framework is forbidden outright here: this is the Linux tree,
# which never has it. On macOS graph.rs allows it through
# rustls-native-certs alone (the design's one exception).
forbidden="$(echo "$tree" | grep -E -x \
  'egui.*|eframe|winit|glow|glutin.*|wayland-.*|x11.*|gtk.*|zbus.*|secret-service|keyring-core|.*-keyring-store|security-framework.*|rmcp.*|fastframe-.*|rfd|notify|ureq|tabletist|tabletist-core|tabletist-mcp|tabletist-menubar|tabletist-appkit' || true)"
if [ -n "$forbidden" ]; then
  echo "tabletist-cli reaches packages it must not:" >&2
  echo "$forbidden" >&2
  failed=1
fi

echo "== readelf -d $binary"
dynamic="$(readelf -d "$binary")"
echo "$dynamic" | grep -E 'NEEDED|RPATH|RUNPATH' || true
if echo "$dynamic" | grep -q -E 'RPATH|RUNPATH'; then
  echo "the program carries a library search path" >&2
  failed=1
fi
allowed='^(libc\.so\.6|libm\.so\.6|libgcc_s\.so\.1|libstdc\+\+\.so\.6|ld-linux-(x86-64|aarch64)\.so\.[0-9]+)$'
needed="$(echo "$dynamic" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')"
for library in $needed; do
  if ! [[ "$library" =~ $allowed ]]; then
    echo "the program needs $library" >&2
    failed=1
  fi
done

echo "== ldd $binary"
resolved="$(ldd "$binary")"
echo "$resolved"
while read -r line; do
  library="$(echo "$line" | awk '{print $1}')"
  library="${library##*/}"
  case "$library" in
    linux-vdso.so.*|linux-gate.so.*) continue ;;
  esac
  if ! [[ "$library" =~ $allowed ]]; then
    echo "the program loads $library" >&2
    failed=1
  fi
  if echo "$line" | grep -q 'not found'; then
    echo "the program cannot find $library" >&2
    failed=1
  fi
done <<<"$resolved"

echo "== $binary --version"
version="$(cargo metadata --locked --no-deps --format-version 1 |
  sed -n 's/.*"name":"tabletist-cli","version":"\([^"]*\)".*/\1/p')"
said="$("$binary" --version)"
echo "$said"
if [ -z "$version" ] || [ "$said" != "tabletist-cli $version" ]; then
  echo "expected tabletist-cli $version" >&2
  failed=1
fi

exit "$failed"
