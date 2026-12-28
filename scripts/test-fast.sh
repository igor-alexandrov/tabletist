#!/usr/bin/env bash
# Opt-in, Linux only: the tests `cargo test --locked --workspace
# --all-targets` runs, under cargo-nextest as test-fast.toml schedules them.
# Needs jq and cargo-nextest 0.9.154 or later. The checks in AGENTS.md are
# still required.
#
#     bash scripts/test-fast.sh
set -euo pipefail

fail() {
    echo "test-fast: $*" >&2
    exit 1
}

[[ $(uname -s) == Linux ]] || fail "Linux only"
(($# == 0)) || fail "takes no arguments: it always runs the whole workspace"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

tests=(--locked --workspace --all-targets)

# The one `tabletist` program this build made, named by cargo. The end to end
# tests in src/ui run it: they would otherwise ask cargo to build it, once in
# each of nextest's processes.
program=$(cargo test "${tests[@]}" --no-run --message-format=json-render-diagnostics |
    jq -ern '[inputs
              | select(.reason == "compiler-artifact" and .target.name == "tabletist"
                       and .target.kind == ["bin"] and (.profile.test | not))
              | .executable]
             | select(length == 1) | .[0]') ||
    fail "the build failed, or did not make exactly one tabletist program"
[[ $program == /* && -f $program && -x $program ]] ||
    fail "not a full path to a program: $program"
export TABLETIST_TEST_PROGRAM=$program

# The PostgreSQL and MySQL tests share databases behind locks and one-time
# setup that hold within one process, not between nextest's, and the SSH
# tests reach servers of the same kind: with any of these set, cargo test
# runs the whole workspace instead, and writes no JUnit report.
for url in TABLETIST_TEST_{PG,MYSQL,MYSQL_PARTIAL_REVOKES,SSH}_URL; do
    if [[ -v $url ]]; then
        echo "test-fast: $url is set, so cargo test runs the tests" >&2
        exec cargo test "${tests[@]}"
    fi
done

cargo nextest run "${tests[@]}" --config-file scripts/test-fast.toml --profile fast

# Nextest keeps its report under the workspace's own target/, even where
# CARGO_TARGET_DIR is elsewhere. A failed run writes it too, but stops above.
echo "$PWD/target/nextest/fast/junit.xml"
