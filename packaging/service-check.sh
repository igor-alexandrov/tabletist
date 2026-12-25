#!/usr/bin/env bash
# service-check.sh <program>: the background service's commands from a built
# package, in folders of their own. Nothing runs, none starts where
# programmatic access was never turned on, and nothing is left of the try.
# That a service serves is tested with a fixture keyring, which no package
# has (crates/tabletist-core/tests/service).
set -euo pipefail

program=${1:?usage: service-check.sh <program>}
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME=$home XDG_CONFIG_HOME=$home/config XDG_STATE_HOME=$home/state
export XDG_DATA_HOME=$home/data XDG_CACHE_HOME=$home/cache XDG_RUNTIME_DIR=$home/run
mkdir -m 700 "$XDG_RUNTIME_DIR"

is_stopped() {
    "$program" service status --format json | grep -F '"state":"stopped"' >/dev/null ||
        { echo "$1: the service is not stopped" >&2; exit 1; }
}

is_stopped 'at first'
code=0
said=$("$program" service start --format json 2>&1) || code=$?
[ "$code" = 5 ] || { echo "service start with access off exited $code: $said" >&2; exit 1; }
grep -F access_off <<<"$said" >/dev/null ||
    { echo "service start said: $said" >&2; exit 1; }
is_stopped 'after a start that was refused'
"$program" service stop --format json | grep -F '"result":"not_running"' >/dev/null
echo 'service: refused and stopped, as it should be'
