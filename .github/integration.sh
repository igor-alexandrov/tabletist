#!/usr/bin/env bash
# Run from the workspace root. Keep Cargo's per-crate working directories
# and libtest's normal scheduling, including tests that share process state.
set -euo pipefail

agent_test=ssh::tests::the_agent_lists_its_keys
common=(agent ddl delete_rows export insert_audit lookup proposals)
bin="${RUNNER_TEMP:?}/integration"

build() {
    local targets=("${common[@]}" files_attach mysql postgres ssh)
    local tests=() name path
    mkdir "$bin"
    for name in "${targets[@]}"; do
        tests+=(--test "$name")
    done
    # Cargo's messages identify the exact binaries even on a warm runner.
    cargo test --locked -p tabletist-db -p tabletist-core --lib "${tests[@]}" \
        --no-run --message-format=json-render-diagnostics |
        jq -r 'select(.reason == "compiler-artifact" and .profile.test and .executable)
               | [.target.name, .executable] | @tsv' |
        while IFS=$'\t' read -r name path; do
            # Keep symbols for backtraces. Only the copies sent to runners
            # lose debug sections, including source line numbers.
            strip --strip-debug -o "$bin/$name" "$path"
        done
    for name in tabletist_core tabletist_db "${targets[@]}"; do
        test -x "$bin/$name" || { echo "Missing test binary: $name" >&2; exit 1; }
    done
    # A mistyped filter passes libtest with zero tests. Check the ignored
    # agent test is present before sending this binary to the SSH runner.
    "$bin/tabletist_db" --ignored --list | grep -Fx "$agent_test: test"
    # Preserve executable bits and compress repeated copies of bundled DuckDB
    # across binaries with a 256 MiB window.
    tar -cf - -C "$RUNNER_TEMP" integration | zstd -T2 --long=28 -o "$RUNNER_TEMP/integration.tar.zst"
}

case "$1" in
    build) build ;;
    unpack) zstd -dc --long=28 "$RUNNER_TEMP/integration.tar.zst" | tar -xf - -C "$RUNNER_TEMP" ;;
    postgres|mysql|mariadb)
        (cd crates/tabletist-core && "$bin/tabletist_core")
        cd crates/tabletist-db
        "$bin/tabletist_db"
        for name in "${common[@]}"; do
            echo "Running $name"
            "$bin/$name"
        done
        if [[ $1 != mariadb ]]; then
            "$bin/files_attach"
        fi
        "$bin/${1/mariadb/mysql}"
        ;;
    ssh-agent)
        cd crates/tabletist-db
        "$bin/tabletist_db" "$agent_test" --ignored --exact
        ;;
    proposals|ssh)
        cd crates/tabletist-db
        "$bin/$1"
        ;;
    *) echo "Unknown integration suite: $1" >&2; exit 1 ;;
esac
