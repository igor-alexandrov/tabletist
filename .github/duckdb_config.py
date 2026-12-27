"""Reuse Cargo's native DuckDB output in CI on the same host."""

import json
from pathlib import Path
import subprocess
import sys


def config(messages, target):
    # Use Cargo's selected output, including on a cache hit. A glob in target/
    # can find other versions, features or toolchains left by a previous build.
    builds = [
        m for m in messages
        if m["reason"] == "build-script-executed" and "#libduckdb-sys@" in m["package_id"]
    ]
    if len(builds) != 1:
        raise SystemExit(f"Expected one bundled DuckDB build, found {len(builds)}")
    build = builds[0]
    # All these profiles build DuckDB with DEBUG=false. Reuse its generated C API
    # bindings too. Preserve link order, whole-archive and platform libraries.
    return "\n".join([
        f"[target.{target}.duckdb]",
        "rustc-link-search = " + json.dumps(build["linked_paths"]),
        "rustc-link-lib = " + json.dumps(build["linked_libs"]),
        "rustc-env = { OUT_DIR = " + json.dumps(build["out_dir"]) + " }",
        "",
    ])


if __name__ == "__main__":
    host = subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
    Path(sys.argv[1]).write_text(config(map(json.loads, sys.stdin.buffer), host), encoding="utf-8")
