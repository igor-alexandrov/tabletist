#!/usr/bin/env bash
# Run from the workspace root. Keep Cargo's per-crate working directories
# and libtest's normal scheduling, including tests that share process state.
set -euo pipefail

agent_test=ssh::tests::the_agent_lists_its_keys
common=(agent ddl delete_rows export insert_audit lookup proposals)
bin="${RUNNER_TEMP:?}/integration"
service_test=servers::a_server_is_written_once_by_what_was_approved
service_program=tabletist-service-fixture

build() {
    local targets=("${common[@]}" files_attach mysql postgres service ssh)
    local tests=() name path
    mkdir "$bin"
    for name in "${targets[@]}"; do
        tests+=(--test "$name")
    done
    # Cargo's messages identify the exact binaries even on a warm runner.
    # The feature builds the background service's tests and the program
    # they run, which is a binary of its own and not a test.
    cargo test --locked -p tabletist-db -p tabletist-core --lib "${tests[@]}" \
        --features tabletist-core/service-fixture \
        --no-run --message-format=json-render-diagnostics |
        jq -r --arg program "$service_program" \
            'select(.reason == "compiler-artifact" and .executable
                    and (.profile.test or .target.name == $program))
               | [.target.name, .executable] | @tsv' |
        while IFS=$'\t' read -r name path; do
            # Keep symbols for backtraces. Only the copies sent to runners
            # lose debug sections, including source line numbers.
            strip --strip-debug -o "$bin/$name" "$path"
        done
    for name in tabletist_core tabletist_db "$service_program" "${targets[@]}"; do
        test -x "$bin/$name" || { echo "Missing test binary: $name" >&2; exit 1; }
    done
    # A mistyped filter passes libtest with zero tests. Check the ignored
    # agent test is present before sending this binary to the SSH runner,
    # and the service's before the database runners.
    "$bin/tabletist_db" --ignored --list | grep -Fx "$agent_test: test"
    "$bin/service" --list | grep -Fx "$service_test: test"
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
    # Proposals held by the background service, answered in a window of its.
    # The path the test was built with is the build runner's.
    service)
        : "${TABLETIST_TEST_PG_URL:-${TABLETIST_TEST_MYSQL_URL:?the server to test}}"
        test -x "$bin/$service_program"
        cd crates/tabletist-core
        TABLETIST_TEST_SERVICE_PROGRAM="$bin/$service_program" "$bin/service" "$service_test" --exact
        ;;
    proposals|ssh)
        cd crates/tabletist-db
        "$bin/$1"
        ;;
    *) echo "Unknown integration suite: $1" >&2; exit 1 ;;
esac
