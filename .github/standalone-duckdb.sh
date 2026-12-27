#!/usr/bin/env bash
# Only in the disposable checkout of a native standalone job. The local
# Cargo config also applies to Clippy and the scripts' nested Cargo calls.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true ]] || exit 1
case ${GITHUB_JOB:-} in
    standalone-windows|standalone-macos) ;;
    *) echo "Only for native standalone jobs" >&2; exit 1 ;;
esac

python=python3
if [[ $RUNNER_OS == Windows ]]; then
    python=python
    # The console uses dev and the suites use test. Drop dependency debug
    # info in both, keeping the workspace's own symbols and assertions.
    cat >> .cargo/config.toml <<'TOML'

[profile.dev.package."*"]
debug = false
[profile.test.package."*"]
debug = false
TOML
fi

# A restored source tree can lack its empty unpack marker. Cargo check
# builds the C++ archives and bindings without also caching a full rlib.
rm -rf target/duckdb-sources
cargo check --locked -p libduckdb-sys --message-format=json-render-diagnostics |
    "$python" .github/duckdb_config.py "$RUNNER_TEMP/duckdb.toml"
cat "$RUNNER_TEMP/duckdb.toml" >> .cargo/config.toml

# The archives contain the objects already. Keep the archives, bindings
# and Cargo fingerprints for the next restore.
find target/debug/build/libduckdb-sys-*/out -type f \( -name '*.o' -o -name '*.obj' \) -delete
