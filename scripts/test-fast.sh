#!/usr/bin/env bash
# Linux only: the tests `cargo test --locked --workspace --all-targets`
# runs, under cargo-nextest as test-fast.toml schedules them. Needs jq and
# cargo-nextest 0.9.154 or later. While working it is opt-in, and the checks
# in AGENTS.md are still required.
#
#     bash scripts/test-fast.sh
#
# CI's Linux test job adds --ci: the build profile its jobs share, no
# service URLs, and a failure where a Redis test was skipped.
set -euo pipefail

fail() {
    echo "test-fast: $*" >&2
    exit 1
}

[[ $(uname -s) == Linux ]] || fail "Linux only"
tests=(--locked --workspace --all-targets)
ci=
if [[ $# == 1 && $1 == --ci ]]; then
    ci=1
    tests+=(--config .github/ci-tests.toml)
elif (($# != 0)); then
    fail "takes only --ci: it always runs the whole workspace"
fi
cd "$(dirname "${BASH_SOURCE[0]}")/.."

service=
for url in TABLETIST_TEST_{PG,MYSQL,MYSQL_PARTIAL_REVOKES,SSH}_URL; do
    if [[ -v $url ]]; then service=$url; fi
done
[[ -z $ci || -z $service ]] || fail "--ci runs without servers, but $service is set"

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
if [[ -n $service ]]; then
    echo "test-fast: $service is set, so cargo test runs the tests" >&2
    exec cargo test "${tests[@]}"
fi

# Nextest keeps its report under the workspace's own target/, even where
# CARGO_TARGET_DIR is elsewhere. A failed run writes it too, but stops here,
# after nextest's summary. Only --ci removes an earlier report first, so its
# Redis check below cannot read a stale one.
report=target/nextest/fast/junit.xml
if [[ -n $ci ]]; then rm -f "$report"; fi
cargo nextest run "${tests[@]}" --config-file scripts/test-fast.toml --profile fast --no-tests=fail
echo "$PWD/$report"

# CI installs redis-server, so a Redis test that says "skipped" lost its
# server. One test means to: it takes the port first. Its line has to be
# there, which shows that the report keeps what passing tests print.
if [[ -n $ci ]]; then
    awk '
        /<testcase / {
            test = $0
            meant = /name="fixtures::redis_server::tests::a_port_another_listener_answers_on_is_not_a_started_server"/
        }
        /skipped: .*redis/ {
            if (meant) seen = 1
            else { print test; print; missed = 1 }
        }
        END { exit (missed || !seen) }
    ' "$report" >&2 || fail "a Redis test was skipped, or the report lacks the tests' output"
fi
