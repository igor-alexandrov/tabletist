#!/usr/bin/env bash
# Run from the workspace root. Keep Cargo's per-crate working directories
# and libtest's normal scheduling, including tests that share process state.
set -euo pipefail

agent_test=ssh::tests::the_agent_lists_its_keys
clickhouse_test=backend::tests::a_clickhouse_session_opens_and_a_test_checks_its_login
clickhouse_filter_test=cell_filter::tests::clickhouse_finds_a_row_by_each_value_offered
service_test=servers::a_server_is_written_once_by_what_was_approved
# The program's own commands on it, served by a service and by a window.
clickhouse_cli_tests=(
    clickhouse_server::the_command_line_reads_clickhouse_through_the_service
    clickhouse_server::the_command_line_reads_clickhouse_through_a_window
    clickhouse_server::the_administrators_rules_hold_on_clickhouse_through_the_service
    clickhouse_server::a_clickhouse_connection_nobody_approved_is_not_read_through_the_service
)
common=(agent ddl delete_rows export insert_audit lookup proposals)
bin="${RUNNER_TEMP:?}/integration"

build() {
    local targets=("${common[@]}" files_attach mysql postgres service ssh)
    local tests=() name path
    # ClickHouse is only read, so the suites the other servers share do not
    # run on it: only its own does.
    targets+=(clickhouse)
    mkdir "$bin"
    for name in "${targets[@]}"; do
        tests+=(--test "$name")
    done
    # Cargo's messages identify the exact binaries even on a warm runner.
    # The feature builds the background service's tests, and Cargo the
    # program they run beside them.
    cargo test --locked --config .github/ci-tests.toml -p tabletist-db -p tabletist-core \
        --lib "${tests[@]}" --features tabletist-core/service-fixture \
        --no-run --message-format=json-render-diagnostics |
        jq -r 'select(.reason == "compiler-artifact" and .profile.test and .executable)
               | [.target.name, .executable] | @tsv' |
        while IFS=$'\t' read -r name path; do
            ln -s "$path" "$bin/$name"
        done
    for name in tabletist_core tabletist_db "${targets[@]}"; do
        test -x "$bin/$name" || { echo "Missing test binary: $name" >&2; exit 1; }
    done
    # A mistyped filter passes libtest with zero tests. Check the ignored
    # agent test and the service's are present before running the suites.
    "$bin/tabletist_db" --ignored --list | grep -Fx "$agent_test: test"
    "$bin/service" --list | grep -Fx "$service_test: test"
}

case "$1" in
    build) build ;;
    clickhouse)
        # Without a URL its tests skip and pass, so each is required, and
        # the tunnel's test has to be among those the filter runs.
        : "${TABLETIST_TEST_CLICKHOUSE_URL:?}" "${TABLETIST_TEST_CLICKHOUSE_HTTPS_URL:?}"
        : "${TABLETIST_TEST_SSH_URL:?}"
        # Its tests that make users and databases skip where the server is
        # not the compose file's own: here that fails them.
        export TABLETIST_TEST_CLICKHOUSE_STRICT=1
        # The core's session on it: a connect, its checks and a Test. And
        # a cell's value, which as a filter finds its row again.
        (
            cd crates/tabletist-core
            for name in "$clickhouse_test" "$clickhouse_filter_test"; do
                "$bin/tabletist_core" "$name" --list | grep -Fx "$name: test"
                "$bin/tabletist_core" "$name" --exact
            done
            for name in "${clickhouse_cli_tests[@]}"; do
                "$bin/service" --list | grep -Fx "$name: test"
            done
            "$bin/service" clickhouse_server::
        )
        cd crates/tabletist-db
        "$bin/tabletist_db" clickhouse:: --list |
            grep -Fx "clickhouse::tests::a_tunnel_carries_the_session_and_tls_checks_the_real_host: test"
        "$bin/tabletist_db" clickhouse::
        "$bin/clickhouse"
        ;;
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
    service)
        : "${TABLETIST_TEST_PG_URL:-${TABLETIST_TEST_MYSQL_URL:?the server to test}}"
        cd crates/tabletist-core
        "$bin/service" "$service_test" --exact
        ;;
    proposals|ssh)
        cd crates/tabletist-db
        "$bin/$1"
        ;;
    *) echo "Unknown integration suite: $1" >&2; exit 1 ;;
esac
