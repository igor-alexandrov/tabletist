#!/usr/bin/env python3
"""Phase 4.8.2.2: five ways to read a DuckDB snapshot's catalog, each in a
fresh engine, in an order that turns (`duckdb_catalog.rs`).

    duckdb_catalog.py time  --probe PHASE_CATALOG --out FILE [--turns 40]
    duckdb_catalog.py check --probe PHASE_CATALOG --writer PHASE_FIXTURE --out FILE

The times are estimates for a diagnosis, not what a command would save. Each
way's reader writes every cell as text, which the product does not, so a way
with more cells has more of that in it; and "no views" does not list the views,
which a product would still have to find among the columns.

`time` reads the fixtures `duckdb_phase.py prepare` wrote, and takes the
performance lock alone by itself: do not run it under flock. `check` is not
timed: it asks whether each way reads what the present one does, of those
fixtures and of two small ones with awkward names, defaults and types, the
second with a view whose table is gone.
"""

import argparse
import concurrent.futures
import json
import os
import shutil
import statistics
import subprocess
import tempfile

import duckdb_phase as phase

WAYS = ("present", "no views", "columns first", "by relation, together", "by relation, each")
FIXTURES = ("small", "large")
AWKWARD = '''
CREATE TABLE plain (id INTEGER PRIMARY KEY, a VARCHAR DEFAULT 'GENERATED ALWAYS AS (1)', b STRUCT(x INTEGER, "y z" VARCHAR),
    c INTEGER[] NOT NULL, d DECIMAL(9,3), e ENUM('a','b'), f MAP(VARCHAR, INTEGER));
CREATE TABLE two (a INTEGER, b INTEGER, c INTEGER UNIQUE, PRIMARY KEY (b, a));
CREATE TABLE gen (id INTEGER, twice INTEGER GENERATED ALWAYS AS (id * 2));
CREATE SCHEMA "odd.s ""q""";
CREATE TABLE "odd.s ""q"""."it's ""a"".b" ("the 'col' "".x" INTEGER, "GENERATED ALWAYS" VARCHAR);
CREATE TABLE "UPPER" ("Id" INTEGER);
CREATE VIEW seen AS SELECT id, a AS shown FROM plain;
CREATE VIEW renamed(p, q) AS SELECT id, a FROM plain;
'''
BROKEN = AWKWARD + "CREATE TABLE gone (id INTEGER); CREATE VIEW broken AS SELECT id FROM gone; DROP TABLE gone;"


def turned(turn):
    """The ways, each first in every fifth turn."""
    at = turn % len(WAYS)
    return WAYS[at:] + WAYS[:at]


def asked(probe, file, way, *more):
    return subprocess.run([probe, file, way, *more], env={}, capture_output=True, text=True)


def summary(rows):
    """Each fixture's and way's median times, against the present way's."""
    lines = []
    for fixture in FIXTURES:
        totals = {}
        for way in WAYS:
            mine = [dict(row["steps"]) for row in rows if (row["fixture"], row["way"]) == (fixture, way)]
            total = [sum(steps.values()) for steps in mine]
            totals[way] = statistics.median(total)
            low, _, high = statistics.quantiles(total, n=4)
            lines.append({
                "fixture": fixture, "way": way, "n": len(mine), "total_ms": totals[way], "quartiles_ms": [low, high],
                "difference_ms": totals[way] - totals["present"],
                "steps_ms": {step: statistics.median(steps[step] for steps in mine) for step in mine[0]},
            })
    return lines


def timed(args):
    import audit

    digest = audit.sha256(args.probe)

    def work(folder):
        probe = shutil.copy(args.probe, folder)
        files = {name: shutil.copy(os.path.join(phase.WORK, "data", f"{name}.duckdb"), folder) for name in FIXTURES}
        if audit.sha256(probe) != digest:
            raise RuntimeError("the probe changed")

        def measure():
            rows = []
            for turn in range(args.turns + 1):
                for fixture, file in files.items():
                    for way in turned(turn):
                        done = asked(probe, file, way)
                        done.check_returncode()
                        if turn:  # the first is a warm-up
                            rows.append({"fixture": fixture, "way": way, **json.loads(done.stdout)})
            return rows

        return measure

    attempts = []
    for _ in range(3):
        rows, seconds, reason = phase.alone(work)
        attempts.append(reason)
        if not reason:
            break
    lines = summary(rows)
    with open(args.out, "w") as file:
        json.dump({"schema": phase.SCHEMA, "probe_sha256": digest, "attempts": attempts, "machine": seconds, "summary": lines, "rows": rows}, file)
    print("disturbed" if reason else "ok")
    for line in lines:
        steps = ", ".join(f"{step} {ms:.2f}" for step, ms in line["steps_ms"].items())
        print(f"{line['fixture']:5} {line['way']:21} n={line['n']} {line['total_ms']:7.2f} [{line['quartiles_ms'][0]:.2f}, {line['quartiles_ms'][1]:.2f}] {line['difference_ms']:+7.2f} | {steps}")
    return bool(reason)


def checked(args):
    found = {}
    with tempfile.TemporaryDirectory(prefix="catalog-") as folder:
        files = {name: os.path.join(phase.WORK, "data", f"{name}.duckdb") for name in FIXTURES}
        for name, sql in (("awkward", AWKWARD), ("broken view", BROKEN)):
            script = os.path.join(folder, "script.sql")
            with open(script, "w") as file:
                file.write(sql)
            # Its path holds a quote, which the probe has to write as SQL does.
            files[name] = os.path.join(folder, f"{name}'s.duckdb")
            subprocess.run([args.writer, "write", script, files[name]], env={}, check=True)
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            for (name, way), done in {(name, way): pool.submit(asked, args.probe, file, way, "check") for name, file in files.items() for way in WAYS}.items():
                found[f"{name}: {way}"] = told(done.result())
    with open(args.out, "w") as file:
        json.dump(found, file, indent=1, sort_keys=True)
    for name, one in found.items():
        print(f"{name}: {json.dumps(one)}")


def told(done):
    """What a check came to, without the engine's words or a path."""
    if done.returncode:
        return {"fails": True}
    said = json.loads(done.stdout)
    marked = said.get("marked")
    return {"fails": False, "same_columns": said["same_columns"], "every_relation_has_a_column_row": said["every_relation_has_a_column_row"], "keys": said["keys"]} | (
        {} if marked is None else {"generated_tables": len(said["tables_excluded_now"]), "marked_as_maybe_generated": len(marked),
                                   "generated_not_marked": sum(one not in marked for one in said["tables_excluded_now"])})


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    for name, do in (("time", timed), ("check", checked)):
        one = commands.add_parser(name)
        one.add_argument("--probe", required=True)
        one.add_argument("--out", required=True)
        one.set_defaults(do=do)
        one.add_argument("--writer", required=True) if name == "check" else one.add_argument("--turns", type=int, default=40)
    args = parser.parse_args()
    raise SystemExit(args.do(args))


if __name__ == "__main__":
    main()
