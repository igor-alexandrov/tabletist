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
# 2. The libraries it loads are the system's own and none of a desktop's,
#    each on a list written here: anything else fails, so that a new one is
#    looked at before it ships.
#    Linux: `readelf -d` needs only the C library, libm, libgcc_s,
#    libstdc++ (the bundled DuckDB is C++) and the loader, with no RPATH or
#    RUNPATH, and `ldd` resolves nothing else.
#    macOS: `otool -L`, no LC_RPATH, and it starts on macOS 11.
#    Windows: `dumpbin -dependents`, with no Visual C++ runtime, and it is a
#    console program.
# 3. `--version` names the program and the workspace's version.
#
# Run from the repository's root, on the system and processor the program is
# for, with cargo on the PATH; on Windows in Git's bash, with dumpbin too.
set -euo pipefail

binary="$1"
[ -x "$binary" ] || { echo "no program at $binary" >&2; exit 1; }
failed=0
system="$(uname -s)"

echo "== cargo tree -p tabletist-cli -e normal"
tree="$(cargo tree --locked -p tabletist-cli -e normal --prefix none --format '{p}' | awk '{print $1}' | sort -u)"
echo "$(echo "$tree" | wc -l) packages"
# security-framework is allowed on macOS alone, and only through
# rustls-native-certs, which reads the system's trusted certificates with it
# (the design's one exception, as in graph.rs). It is the keychain's crate.
keychain='security-framework.*'
if [ "$system" = Darwin ]; then
  keychain='none-forbidden'
  through="$(cargo tree --locked -p tabletist-cli -e normal --prefix none --depth 1 \
    --format '{p}' -i security-framework | awk 'NR > 1 {print $1}' | sort -u)"
  if [ "$through" != rustls-native-certs ]; then
    echo "security-framework is reached through: $through" >&2
    failed=1
  fi
fi
forbidden="$(echo "$tree" | grep -E -x \
  "$keychain|egui.*|eframe|winit|glow|glutin.*|wayland-.*|x11.*|gtk.*|zbus.*|secret-service|keyring-core|.*-keyring-store|rmcp.*|fastframe-.*|rfd|notify|ureq|tabletist|tabletist-core|tabletist-mcp|tabletist-menubar|tabletist-appkit" || true)"
if [ -n "$forbidden" ]; then
  echo "tabletist-cli reaches packages it must not:" >&2
  echo "$forbidden" >&2
  failed=1
fi

linux() {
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
}

# What the graph links: DuckDB is C++, whoami asks SystemConfiguration for
# the computer's name, rustls-native-certs asks Security for the trusted
# certificates, and both use CoreFoundation.
macos() {
  echo "== otool -L $binary"
  local allowed='^(/usr/lib/(libSystem\.B|libc\+\+\.1|libiconv\.2|libobjc\.A)\.dylib|/System/Library/Frameworks/(CoreFoundation|Security|SystemConfiguration)\.framework/Versions/A/(CoreFoundation|Security|SystemConfiguration))$'
  local libraries library commands least
  libraries="$(otool -L "$binary" | awk 'NR > 1 {print $1}')"
  echo "$libraries"
  [ -n "$libraries" ] || { echo "otool names no library" >&2; failed=1; }
  while read -r library; do
    if ! [[ "$library" =~ $allowed ]]; then
      echo "the program loads $library" >&2
      failed=1
    fi
  done <<<"$libraries"
  commands="$(otool -l "$binary")"
  if grep -q LC_RPATH <<<"$commands"; then
    echo "the program carries a library search path" >&2
    failed=1
  fi
  # Newer linkers write minos, older ones version under another command.
  least="$(awk '/cmd LC_/ {in_it = /LC_BUILD_VERSION|LC_VERSION_MIN_MACOSX/}
    in_it && ($1 == "minos" || $1 == "version") {print $2; exit}' <<<"$commands")"
  echo "starts on macOS $least"
  if [ -z "$least" ] || [ "${least%%.*}" -gt 11 ]; then
    echo "the program must start on macOS 11" >&2
    failed=1
  fi
}

# The app's own list, as its release 0.11.1 imports them, without a window's:
# comctl32, dwmapi, gdi32, imm32, opengl32, shell32, shlwapi,
# uiautomationcore and uxtheme. user32 is for Pageant's messages, which the
# drivers' SSH library can send; standalone mode has no SSH.
windows() {
  echo "== dumpbin -dependents $binary"
  local allowed='^(advapi32|api-ms-win-core-synch-l1-2-0|bcrypt|bcryptprimitives|combase|crypt32|kernel32|ntdll|ole32|oleaut32|rstrtmgr|secur32|user32|userenv|ws2_32)\.dll$'
  local libraries library
  libraries="$(dumpbin -nologo -dependents "$binary" | tr -d '\r' |
    awk 'NF == 1 && tolower($1) ~ /\.(dll|drv)$/ && !/^Dump/ {print tolower($1)}' | sort -u)"
  echo "$libraries"
  [ -n "$libraries" ] || { echo "dumpbin names no library" >&2; failed=1; }
  while read -r library; do
    if ! [[ "$library" =~ $allowed ]]; then
      echo "the program loads $library" >&2
      failed=1
    fi
  done <<<"$libraries"
  local headers
  headers="$(dumpbin -nologo -headers "$binary")"
  if ! grep -q 'subsystem (Windows CUI)' <<<"$headers"; then
    echo "the program is not a console program" >&2
    failed=1
  fi
}

case "$system" in
  Linux) linux ;;
  Darwin) macos ;;
  MINGW* | MSYS*) windows ;;
  *) echo "no list of libraries for $system" >&2; exit 1 ;;
esac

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
