#!/usr/bin/env python3
"""Phase 4.8.2.2: standalone DuckDB commands of a parent and a candidate.

    duckdb_phase.py prepare --writer PHASE_FIXTURE
    duckdb_phase.py parity   --parent DIR --candidate DIR --out FILE
    duckdb_phase.py run      --parent DIR --candidate DIR --out DIR [--blocks 8]
    duckdb_phase.py diagnose --program DIR --out FILE [--turns 20]
    duckdb_phase.py report DIR

A role's DIR holds its programs, `hashes` (sha256sum's lines, each program
once and no other), `rev` (the commit) and `toolchain`. One built from a commit
and a change holds the change as `source.patch`, and the diagnostic one, which
no campaign takes, its patch as `diagnostic.patch`. What a DIR says is read
once: every copy a block runs is held to that. Both roles read DuckDB. The jail, the timer, the answers' checks and the arithmetic are the
audit's (AUDIT.md), and none of its files is changed. Run from anywhere; the
fixtures and the jail are in target/phase4822.

A block is both programs, one after the other, in the order A B or B A. It
holds the machine's performance lock alone from its copies to its last
answer, and lets go of it to wait where the machine is not quiet.
"""

import argparse
import concurrent.futures
import fcntl
import glob
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
WORK = os.path.join(ROOT, "target", "phase4822")
LOCK = f"/tmp/tabletist-parallel-{os.getuid()}-performance.lock"
ROLES = ("parent", "candidate")
REQUIRED = {role: {"tabletist", "tabletist-cli"} for role in ROLES} | {"diagnostic": {"tabletist-cli", "phase_fixture"}}
MARK = b"PHASE4822 {"  # what the diagnostic program writes, and no other holds
PROGRAMS = {"tabletist-cli": ["/app/tabletist-cli"], "tabletist --standalone": ["/app/tabletist", "--standalone"]}
ENGINES = {"sqlite": "SQLite", "small": "DuckDB, 6 tables", "large": "DuckDB, 236 relations"}
ORDINARY = ("SELECT 1", "point lookup", "100 rows", "aggregate of 1,000,000")
TURNS = 5  # the first is a warm-up
SETTLE = 12  # seconds a block may wait for quiet while it holds the lock
SCHEMA = "tabletist-duckdb-phase/1"


def order(block):
    return ROLES if block % 2 == 0 else ROLES[::-1]


# The fixtures.


VALUES = ("{0}", "'text {0}'", "{0}.25", "TIMESTAMP '2026-01-0{0} 12:30:00'")


def larger():
    """What the larger fixture has beside the audit's six tables: 200 plain
    tables of 20 columns and three rows in four schemas, 20 views and 10 tables with a
    generated column, neither of which is served."""
    yield "CREATE SCHEMA sales; CREATE SCHEMA stock; CREATE SCHEMA staff;"
    for number in range(200):
        schema = ("main", "sales", "stock", "staff")[number % 4]
        columns = ", ".join(f"f{at:02} {('INTEGER', 'VARCHAR', 'DECIMAL(12,2)', 'TIMESTAMP')[at % 4]}" for at in range(1, 20))
        yield f"CREATE TABLE {schema}.t{number:03} (id INTEGER PRIMARY KEY, {columns});"
        rows = ", ".join("(" + ", ".join([str(row)] + [VALUES[at % 4].format(row) for at in range(1, 20)]) + ")" for row in (1, 2))
        yield f"INSERT INTO {schema}.t{number:03} VALUES {rows}, (3{', NULL' * 19});"
        if number % 10 == 0:
            yield f"CREATE VIEW {schema}.v{number:03} AS SELECT id, f01 FROM {schema}.t{number:03};"
        if number % 20 == 0:
            yield f"CREATE TABLE {schema}.g{number:03} (id INTEGER, twice INTEGER GENERATED ALWAYS AS (id * 2));"


def prepare(args):
    import audit

    data = os.path.join(WORK, "data")
    audit.make_data(data)
    subprocess.run(["cc", "-O2", "-Wall", "-Wextra", "-o", os.path.join(WORK, "clock"), os.path.join(HERE, "clock.c")], check=True)
    with open(os.path.join(data, "duckdb.sql")) as file:
        small = file.read()
    with open(os.path.join(data, "large.sql"), "w") as file:
        file.write(small + "\n" + "\n".join(larger()))
    for name, script in (("small", "duckdb.sql"), ("large", "large.sql")):
        file = os.path.join(data, f"{name}.duckdb")
        if not os.path.exists(file):
            subprocess.run([args.writer, "write", os.path.join(data, script), file], check=True)
            os.chmod(file, 0o644)
    jail()


def jail():
    import audit

    kept = glob.glob(os.path.join(WORK, "audit-jail-*"))
    script = os.path.join(HERE, "standalone-jail.sh")
    tree = kept[0] if kept else subprocess.run([script, "--make", WORK], capture_output=True, text=True, check=True).stdout.strip()
    for folder in ("etc/tabletist/standalone/profiles", "srv/tabletist/snapshots", "audit"):
        os.makedirs(os.path.join(tree, folder), mode=0o755, exist_ok=True)
    files = {"sqlite": ("sqlite", "text", "audit.sqlite3"), "small": ("duckdb", "VARCHAR", "small.duckdb"), "large": ("duckdb", "VARCHAR", "large.duckdb")}
    for name, (engine, text, file) in files.items():
        profile = audit.PROFILE.format(engine=engine, path=f"/srv/tabletist/snapshots/{file}", text=text)
        audit.write(os.path.join(tree, f"etc/tabletist/standalone/profiles/{name}.toml"), profile)
    for file in [one[2] for one in files.values()] + ["expected.json"]:
        source, copy = os.path.join(WORK, "data", file), os.path.join(tree, "srv/tabletist/snapshots", file)
        if not os.path.exists(copy) or audit.sha256(copy) != audit.sha256(source):
            shutil.copy(source, copy)
            os.chmod(copy, 0o644)
    for name in ("audit.py", "audit_inside.py", "audit_stats.py", "duckdb_phase.py"):
        shutil.copy(os.path.join(HERE, name), os.path.join(tree, "audit", name))
    return tree


# The programs.


def manifest(folder, role):
    """What `folder` holds for `role`: its programs by name with the SHA-256
    each has, and what they were built from. Refused unless it is exactly the
    role's programs, each once and each the file its line names."""
    import audit

    def text(name):
        path = os.path.join(folder, name)
        if not os.path.exists(path):
            sys.exit(f"the {role}'s {name} is lacking in {folder}")
        with open(path) as file:
            return file.read()

    programs = {}
    for line in text("hashes").splitlines():
        found = re.fullmatch(r"([0-9a-f]{64}) [ *](.+)", line)
        if not found:
            sys.exit(f"the {role}'s hashes have a line that is none")
        name = os.path.basename(found[2])
        if name in programs:
            sys.exit(f"the {role}'s hashes name {name} twice")
        programs[name] = found[1]
    if programs.keys() != REQUIRED[role]:
        sys.exit(f"the {role} has to have {sorted(REQUIRED[role])} and no other, and has {sorted(programs)}")
    for name, digest in programs.items():
        path = os.path.join(folder, name)
        if not os.path.isfile(path) or audit.sha256(path) != digest:
            sys.exit(f"the {role}'s {name} is not the file its hashes name")
    with open(os.path.join(folder, "tabletist-cli"), "rb") as file:
        marked = MARK in file.read()
    if marked != (role == "diagnostic"):
        sys.exit(f"the {role}'s tabletist-cli is {'the' if marked else 'not a'} diagnostic one")
    commit = text("rev").strip()
    if not re.fullmatch(r"[0-9a-f]{40}", commit):
        sys.exit(f"the {role}'s rev is no commit")
    said = {"role": role, "commit": commit, "tree": git("rev-parse", "--verify", commit + "^{tree}"), "toolchain": text("toolchain").splitlines(), "programs": programs}
    for name in ("source.patch", "diagnostic.patch"):
        if os.path.exists(os.path.join(folder, name)):
            said[name] = audit.sha256(os.path.join(folder, name))
    if ("diagnostic.patch" in said) != (role == "diagnostic"):
        sys.exit(f"the {role} {'lacks' if role == 'diagnostic' else 'has'} a diagnostic.patch")
    return said


def git(*words):
    done = subprocess.run(["git", "-C", ROOT, *words], capture_output=True, text=True)
    if done.returncode:
        sys.exit(f"git {' '.join(words)}: {done.stderr.strip()}")
    return done.stdout.strip()


def paired(args):
    """Both roles' manifests, of one compiler. Two that were built from one
    commit and are not the same programs have to say what was changed."""
    both = {role: manifest(getattr(args, role), role) for role in ROLES}
    parent, candidate = both.values()
    compiler = lambda one: [line for line in one["toolchain"] if not line.endswith("Cargo.lock")]
    if compiler(parent) != compiler(candidate):
        sys.exit("the two roles were built by two compilers")
    if parent["commit"] == candidate["commit"] and parent["programs"] != candidate["programs"] and "source.patch" not in candidate:
        sys.exit("the candidate is another build of the parent's commit: it needs its source.patch")
    return both


def copied(folder, to, programs):
    """A fresh copy of a role's programs, as where a file lies changes its
    memory. Held to `programs`, which were read when the work began, and not
    to what the folder says now."""
    import audit

    os.makedirs(to)
    for name, digest in programs.items():
        shutil.copy(os.path.join(folder, name), os.path.join(to, name))
        os.chmod(os.path.join(to, name), 0o755)
        if audit.sha256(os.path.join(to, name)) != digest:
            sys.exit(f"the copy of {name} is not the program this began with")
    shutil.copy(os.path.join(WORK, "clock"), to)


def jailed(tree, apps, *words):
    done = subprocess.run(
        [os.path.join(HERE, "standalone-jail.sh"), tree, apps, "/usr/bin/python3", "-B", "/audit/duckdb_phase.py", *words],
        stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=600,
    )
    if done.returncode:
        raise RuntimeError(f"{done.returncode}: {done.stderr[-2500:]}")
    return json.loads(done.stdout)


# Inside the jail.


def inside_guard():
    if not os.path.exists("/etc/tabletist/standalone/profiles/large.toml") or os.path.exists("/home") or os.getuid() != 1000:
        sys.exit("this runs only inside the jail duckdb_phase.py makes")


DISCOVERY = ("connections", "capabilities", "schemas", "tables", "describe", "describe, 50 columns")
INVESTIGATION = ("search", "describe", "query: point lookup", "query: join and group", "query: page of 100")
TIMED = {"discovery": DISCOVERY, "investigation": INVESTIGATION}


def asks(lead):
    """Every command by name: the audit's own, which are timed, and those
    that only the comparison asks."""
    import audit_inside as inside

    js = ["--format", "json"]
    ask = lambda *words: [*lead, *words, *js]
    query = lambda sql: ask("query", "shop", sql)
    asked = dict.fromkeys((*INVESTIGATION[2:], *(f"query: {name}" for name in ORDINARY)))
    timed = {
        "connections": ask("connections"), "capabilities": ask("capabilities", "shop"), "schemas": ask("schemas", "shop"), "tables": ask("tables", "shop"),
        "describe": ask("describe", "shop", "orders"), "describe, 50 columns": ask("describe", "shop", "wide"), "search": ask("search", "shop", "customer"),
        **{name: [*lead, "query", "shop", inside.QUERIES[name.removeprefix("query: ")], "--limit", "5000", "--format", "json"] for name in asked},
    }
    return timed | {
        "doctor": ask("doctor"), "queries": ask("queries", "shop"), "run": ask("run", "shop", "customer_by_id", "--param", "id=4242"),
        "tables of a schema": ask("tables", "shop", "--schema", "sales"), "tables of no schema": ask("tables", "shop", "--schema", "nowhere"),
        "describe typed": ask("describe", "shop", "t000"), "describe in a schema": ask("describe", "shop", "sales.t001"),
        "describe a view": ask("describe", "shop", "v000"), "describe generated": ask("describe", "shop", "g000"), "describe nothing": ask("describe", "shop", "missing"),
        "search for columns": ask("search", "shop", "customer", "--type", "column"), "search for a view": ask("search", "shop", "v000"),
        "typed rows": query("SELECT id, f01, f02, f03 FROM t000 ORDER BY id LIMIT 5"),
        "cut short": ask("query", "shop", "SELECT id FROM big ORDER BY id", "--limit", "3"),
        "no column": query("SELECT missing FROM customers"), "no table": query("SELECT 1 FROM missing"),
        "a view": query("SELECT id FROM v000"), "a generated column's table": query("SELECT id FROM g000"),
        "the catalog": query("SELECT table_name FROM duckdb_tables()"), "a file": query("SELECT * FROM read_csv('/etc/passwd')"),
        "a write": query("DELETE FROM customers"), "a setting": query("SET threads = 8"), "an attach": query("ATTACH ':memory:' AS m"),
        "no connection": ask("tables", "missing"),
    }


# What each answer has to be, from the fixtures and never from a program: two
# roles that fail alike do not pass.

REFUSALS = {  # exit and code, on DuckDB and, where it is another, on SQLite
    "tables of no schema": (4, "unknown_schema"), "describe a view": (4, "unknown_table"), "describe generated": (4, "unknown_table"),
    "describe nothing": (4, "unknown_table"), "no column": (6, "query_failed"), "no table": (6, "query_failed"), "a view": (6, "query_failed"),
    "a generated column's table": (6, "query_failed"), "the catalog": (5, "not_allowed"), "a file": (5, "not_allowed"), "a write": (5, "not_read_only"),
    "a setting": (5, "not_allowed"), "an attach": (5, "not_allowed"), "no connection": (4, "unknown_connection"), "search for columns": (2, "not_supported"),
}
ONLY_LARGE = {"tables of a schema": (4, "unknown_schema"), "describe typed": (4, "unknown_table"), "describe in a schema": (4, "unknown_table"), "typed rows": (6, "query_failed")}
ON_SQLITE = {"the catalog": (6, "query_failed"), "a file": (6, "query_failed"), "search for columns": None}
# A query's columns on DuckDB: an integer's sum is a HUGEINT, which its Arrow
# answers give as DECIMAL(38,0), written as text.
I, B, H, V = (("numeric", "INTEGER"), ("numeric", "BIGINT"), ("numeric", "DECIMAL(38,0)"), ("text", "VARCHAR"))
SHAPES = {
    "SELECT 1": [("one", I)], "point lookup": [("id", I), ("name", V)], "join and group": [("city", V), ("n", B), ("cents", H)],
    **dict.fromkeys(("page of 100", "100 rows"), [("id", I), ("label", V), ("bucket", I)]), "aggregate of 1,000,000": [("kind", I), ("n", B), ("total", H)],
}


def refusal(name, engine):
    if engine == "sqlite" and name in ON_SQLITE:
        return ON_SQLITE[name]
    return REFUSALS.get(name) or (ONLY_LARGE.get(name) if engine != "large" else None)


def table_names(engine, schema):
    import audit

    at = ("main", "sales", "stock", "staff").index(schema)
    plain = [f"t{number:03}" for number in range(at, 200, 4)] if engine == "large" else []
    return sorted([*audit.TABLES, *plain] if schema == "main" else plain)


def wrong(name, engine, result, want):
    """Why `result` is not what `name` has to answer, or None. `want` is the
    audit's expected digests, Python's sqlite3's."""
    import audit
    import audit_inside as inside

    duck = engine != "sqlite"
    said, errors = result["stdout"], result["stderr"]
    if refused := refusal(name, engine):
        fine = result["exit"] == refused[0] and said == "" and isinstance(errors, dict) and errors.keys() == {"error"}
        fine = fine and errors["error"].get("code") == refused[1] and bool(errors["error"].get("message"))
        return None if fine and isinstance(errors["error"]["message"], str) else f"is not refused as {refused}"
    if result["exit"] != 0 or errors != "" or not isinstance(said, dict):
        return f"is no answer: exit {result['exit']}"

    def same(what, is_, has):
        # As JSON, so that 1, 1.0 and true are three things.
        return None if json.dumps(is_, sort_keys=True) == json.dumps(has, sort_keys=True) else f"has another {what}: {str(is_)[:200]}"

    def described(table, schema, columns, keys):
        has = {"schema": schema, "name": table, "kind": "table", "primary_key": keys, "columns": [{"name": n, "type": t, "nullable": null} for n, t, null in columns]}
        return same("description", {key: value for key, value in said.items() if key != "indexes"}, has) or (
            "has indexes" if duck and "indexes" in said else None)

    def answered(columns, rows=None, cut=False):
        if said.keys() != {"columns", "rows", "row_count", "truncated", "took_ms"} | ({"truncated_by"} if cut else set()):
            return f"has other members: {sorted(said)}"
        if type(said["took_ms"]) is not int or said["took_ms"] < 0 or said["truncated"] is not cut or said["row_count"] != len(said["rows"]):
            return "has a wrong count, time or cut"
        names = [name for name, _ in columns]
        if [one["name"] for one in said["columns"]] != names:
            return "has other columns"
        if duck:
            if found := same("types", said["columns"], [{"name": n, "kind": kind, "type": of} for n, (kind, of) in columns]):
                return found
            for row in said["rows"]:
                if len(row) != len(columns) or any(cell is not None and type(cell) is not (int if of in ("INTEGER", "BIGINT") else str) for cell, (_, (_, of)) in zip(row, columns)):
                    return f"has a cell of another type: {row}"
        return same("rows", said["rows"], rows) if rows is not None else None

    integer, text = "INTEGER", "VARCHAR" if duck else "TEXT"
    connection = {"name", "access", "capabilities", "engine", "execution", "limits", "parameters", "rows", "timeout_s"}
    if name in ("connections", "capabilities"):
        if name == "connections" and (said.keys() != {"connections"} or len(said["connections"]) != 1):
            return "has other connections"
        one = said["connections"][0] if name == "connections" else said
        if one.keys() != connection:
            return f"has other members: {sorted(one)}"
        can = {key: key != "write" for key in ("describe_tables", "explain", "list_schemas", "list_tables", "parameters", "queries", "query", "write")}
        return same("connection", one, {
            "name": "shop", "access": "read", "capabilities": can, "engine": "DuckDB" if duck else "SQLite", "execution": "read_only_transaction",
            "limits": {"rows": 5000, "timeout_seconds": 30}, "parameters": "?", "rows": 5000, "timeout_s": 30,
        })
    if name == "schemas":
        rest = ["sales", "staff", "stock"] if engine == "large" else []
        return same("schemas", said, {"default": "main", "schemas": ["main", *rest]})
    if name in ("tables", "tables of a schema"):
        schema = "main" if name == "tables" else "sales"
        count = lambda table: {"rows_estimate": audit.TABLES[table][0] if table in audit.TABLES else 3} if duck else {}
        return same("tables", said, {"schema": schema, "tables": [{"schema": schema, "name": table, "kind": "table", **count(table)} for table in table_names(engine, schema)]})
    if name == "describe":
        return described("orders", "main", [("id", integer, not duck), ("customer_id", integer, False), ("status", text, False), ("total_cents", integer, False)], ["id"])
    if name == "describe, 50 columns":
        return described("wide", "main", [("id", integer, not duck), *((column, integer, True) for column in audit.WIDE)], ["id"])
    if name in ("describe typed", "describe in a schema"):
        types = ("INTEGER", "VARCHAR", "DECIMAL(12,2)", "TIMESTAMP")
        where = ("t000", "main") if name == "describe typed" else ("t001", "sales")
        return described(*where, [("id", "INTEGER", False), *((f"f{at:02}", types[at % 4], True) for at in range(1, 20))], ["id"])
    if name.startswith("search"):
        found = [{"kind": "table", "schema": "main", "table": "customers"}] if name == "search" else []
        if not duck and name != "search for a view":
            found += [{"kind": "column", "schema": "main", "table": table, "column": "customer_id", "type": "INTEGER"} for table in ("events", "orders")]
        return same("matches", said, {"columns": "not_supported" if duck else "searched", "matches": found, "schemas_left_out": False, "truncated": False})
    if name == "doctor":
        fine = said["status"] == "ready" and said["ready"] is True and said["connections_served"] == 1 and said["profile"] == engine and said["actions"] == []
        return None if fine and said["checks"] and all(check["ok"] is True for check in said["checks"]) else "is not ready"
    if name == "queries":
        (one,) = said["queries"]
        return same("query", {key: value for key, value in one.items() if key != "publication"}, {
            "name": "customer_by_id", "revision": 1, "title": "A customer", "parameters": [{"name": "id", "nullable": False, "type": "integer"}],
            "columns": [{"name": "name", "kind": "varchar" if duck else "text"}],
        }) or (None if re.fullmatch("pub_[0-9a-f]{32}", one["publication"]) else "has no publication")
    if name == "run":
        ran = said.pop("query", None)
        found = answered([("name", V)], [["Customer 4242"]])
        said["query"] = ran
        return found or (None if ran and ran.keys() == {"name", "publication", "revision"} else "has no query")
    if name == "typed rows":
        rows = [[row, f"text {row}", f"{row}.25", f"2026-01-0{row} 12:30:00"] for row in (1, 2)] + [[3, None, None, None]]
        return answered([("id", I), ("f01", V), ("f02", ("numeric", "DECIMAL(12,2)")), ("f03", ("temporal", "TIMESTAMP"))], rows)
    if name == "cut short":
        return answered([("id", I)], [[1], [2], [3]], cut=True) or same("reason", said["truncated_by"], "row_limit")
    query = name.removeprefix("query: ")
    if found := answered(SHAPES[query]):
        return found
    digest = inside.digest([one["name"] for one in said["columns"]], said["rows"])
    return same("rows", digest, want[query]["json"])


def parsed(code, out, errors):
    def read(text):
        try:
            return json.loads(text)
        except ValueError:
            return text

    return {"exit": code, "stdout": read(out), "stderr": read(errors)}


def clocked(command, name, engine, want):
    """One timed command, held to what it has to answer once its clock stopped."""
    import audit_inside as inside

    figures, out, errors = inside.clocked(command)
    told = "\n".join(line for line in errors.splitlines() if not line.startswith(MARK.decode()))
    if why := wrong(name, engine, parsed(figures.pop("exit"), out, told), want):
        raise inside.Wrong(f"{engine}, {name} {why}: {errors[:300]}")
    return figures, errors


def measured():
    """One role's turn: every engine and both programs in each round."""
    import audit_inside as inside

    samples, want = [], inside.expected()

    def add(scenario, operation, turn, **metrics):
        samples.append({"scenario": scenario, "operation": operation, "warmup": turn == 0, "metrics": metrics})

    kept = ("wall_ms", "cpu_ms", "peak_rss", "bytes")
    cases = [(f"{program}, {shown}", engine, asks([*lead, "--profile", engine]))
             for program, lead in PROGRAMS.items() for engine, shown in ENGINES.items()]
    for turn in range(TURNS):
        for scenario, engine, commands in cases:
            for flow, names in TIMED.items():
                began, each = time.perf_counter(), []
                for number, name in enumerate(names, 1):
                    one, _ = clocked(commands[name], name, engine, want)
                    each.append(one)
                    add(scenario, f"{flow}, step {number}: {name}", turn, **{key: one[key] for key in kept})
                add(scenario, flow, turn, wall_ms=(time.perf_counter() - began) * 1000,
                    commands_ms=sum(one["wall_ms"] for one in each), cpu_ms=sum(one["cpu_ms"] for one in each),
                    peak_rss=max(one["peak_rss"] for one in each), bytes=sum(one["bytes"] for one in each))
            for name in ORDINARY:
                one, _ = clocked(commands[f"query: {name}"], f"query: {name}", engine, want)
                add(scenario, f"query: {name}", turn, **{key: one[key] for key in kept})
    return samples


def compared():
    """Each answer whole: its exit, its words and, of JSON, its objects."""
    said = {}
    for program, lead in PROGRAMS.items():
        for engine in ENGINES:
            for name, command in asks([*lead, "--profile", engine]).items():
                done = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True)
                said[f"{program}|{engine}|{name}"] = parsed(done.returncode, done.stdout, done.stderr)
    return said


def phases(text):
    """The diagnostic program's line, among what else it says."""
    (line,) = [line for line in text.splitlines() if line.startswith("PHASE4822 ")]
    return json.loads(line.removeprefix("PHASE4822 "))


def diagnosed(turns):
    """The instrumented tabletist-cli alone: where its time goes."""
    import audit_inside as inside

    rows, want = [], inside.expected()
    for turn in range(turns + 1):
        for engine in ENGINES:
            commands = asks([*PROGRAMS["tabletist-cli"], "--profile", engine])
            for name in dict.fromkeys((*DISCOVERY, *INVESTIGATION, *(f"query: {name}" for name in ORDINARY))):
                figures, errors = clocked(commands[name], name, engine, want)
                if turn:
                    rows.append({"engine": engine, "operation": name, **figures, **phases(errors)})
    return rows


def probed(turns):
    return [json.loads(subprocess.run(["/app/phase_fixture", "probe", f"/srv/tabletist/snapshots/{name}.duckdb"], capture_output=True, text=True, check=True).stdout) | {"engine": name}
            for _ in range(turns) for name in ("small", "large")]


# A block, and the lock.


def quiet(limit):
    """Whether three calm seconds in a row came within `limit`."""
    import audit

    calm, ends = 0, time.monotonic() + limit
    while calm < 3 and time.monotonic() < ends:
        now = audit.second()
        calm = calm + 1 if not now["compilers"] and now["cpus_busy"] < 2.5 and not now["memory_pressure"] else 0
    return calm >= 3


def alone(work, patience=3600):
    """`work(temporary folder)` with the lock held alone, from before the
    machine is asked whether it is quiet. Where it is not, the lock is let go
    before the wait."""
    import audit
    import audit_stats

    ends = time.monotonic() + patience
    while True:
        with open(LOCK) as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            with tempfile.TemporaryDirectory(prefix="programs-") as folder:
                prepared = work(folder)
                if quiet(SETTLE):
                    seconds, over = [], threading.Event()

                    def watch():
                        while not over.is_set():
                            seconds.append(audit.second())

                    watcher = threading.Thread(target=watch)
                    watcher.start()
                    try:
                        answer = prepared()
                    finally:
                        over.set()
                        watcher.join()
                    return answer, seconds, audit_stats.disturbed(seconds)
        if time.monotonic() > ends:
            sys.exit("the machine was not quiet in time: run the same command again to go on")
        time.sleep(20)


def campaign_of(args):
    import audit

    data = os.path.join(WORK, "data")
    return {
        "schema": SCHEMA, "blocks": args.blocks, "turns": TURNS,
        "roles": paired(args), "checkout": {"commit": git("rev-parse", "HEAD"), "changed": git("status", "--short", "--untracked-files=all").splitlines()},
        "data": {name: audit.sha256(os.path.join(data, name)) for name in sorted(os.listdir(data))},
        "tools": {name: audit.sha256(os.path.join(HERE, name)) for name in ("duckdb_phase.py", "audit.py", "audit_inside.py", "audit_stats.py", "clock.c", "standalone-jail.sh")},
        "host": audit.host(),
    }


def run(args):
    import audit

    campaign = campaign_of(args)
    mark = audit.begin(args.out, campaign)
    tree = jail()
    for block in range(args.blocks):
        path = os.path.join(args.out, f"block-{block}.json")
        for _ in range(0 if os.path.exists(path) else 3):
            def work(folder):
                for role in ROLES:
                    copied(getattr(args, role), os.path.join(folder, role), campaign["roles"][role]["programs"])
                return lambda: {role: jailed(tree, os.path.join(folder, role), "inside", "measure") for role in order(block)}

            began = time.monotonic()
            samples, seconds, reason = alone(work)
            status = "disturbed" if reason else "ok"
            result = {"campaign": mark, "block": block, "order": order(block), "status": status, "reason": reason, "machine": seconds, "samples": samples}
            audit.keep(audit.rejected_path(args.out, f"block-{block}", status) if reason else path, result)
            print(f"block {block}: {status}, {time.monotonic() - began:.0f} s {reason or ''}", flush=True)
            if not reason:
                break
        if not os.path.exists(path):
            sys.exit(f"block {block} was disturbed three times")


def parity(args):
    """Each role's answers against what they have to be, and then against the
    other's."""
    tree, roles = jail(), paired(args)
    with open(os.path.join(WORK, "data", "expected.json")) as file:
        want = json.load(file)
    with tempfile.TemporaryDirectory(prefix="programs-") as folder:
        for role in ROLES:
            copied(getattr(args, role), os.path.join(folder, role), roles[role]["programs"])
        # Nothing is timed here, so the two run at once.
        with concurrent.futures.ThreadPoolExecutor() as pool:
            asked = {role: pool.submit(jailed, tree, os.path.join(folder, role), "inside", "compare") for role in ROLES}
            said = {role: one.result() for role, one in asked.items()}
    faults = {role: broken(said[role], want) for role in ROLES}
    found = differences(*(said[role] for role in ROLES))
    with open(args.out, "w") as file:
        json.dump({"roles": roles, "faults": faults, "differences": found, "answers": said}, file, indent=1)
    print(f"{len(said['parent'])} answers a role, {sum(map(len, faults.values()))} not as they have to be, {len(found)} differ")
    for line in [f"{role}: {name} {why}" for role, those in faults.items() for name, why in those.items()][:40] + found[:20]:
        print(" ", line)
    return bool(found or any(faults.values()))


def broken(answers, want):
    """{answer: why it is not what it has to be}, and each that is lacking."""
    faults = {}
    for program, lead in PROGRAMS.items():
        for engine in ENGINES:
            for name in asks(lead):
                key = f"{program}|{engine}|{name}"
                why = wrong(name, engine, answers[key], want) if key in answers else "is lacking"
                if why:
                    faults[key] = why
    return faults


def differences(parent, candidate):
    """The answers that are not the same, types and all: to Python 1 == 1.0
    and 1 == True, and to a caller they are not."""
    def whole(one):
        # How long it took is no part of an answer; `wrong` says it is a time.
        said = one.get("stdout") if isinstance(one, dict) else None
        timeless = {**one, "stdout": {**said, "took_ms": 0}} if isinstance(said, dict) and "took_ms" in said else one
        return json.dumps(timeless, sort_keys=True)

    return sorted(name for name in parent.keys() | candidate.keys() if name not in parent or name not in candidate or whole(parent[name]) != whole(candidate[name]))


def diagnose(args):
    tree, said = jail(), manifest(args.program, "diagnostic")

    def work(folder):
        apps = os.path.join(folder, "diagnostic")
        copied(args.program, apps, said["programs"])
        return lambda: {"program": said, "commands": jailed(tree, apps, "inside", "diagnose", str(args.turns)), "probe": jailed(tree, apps, "inside", "probe", str(args.turns))}

    for _ in range(3):
        answer, seconds, reason = alone(work)
        if not reason:
            break
        print("disturbed:", reason, flush=True)
    with open(args.out, "w") as file:
        json.dump({"schema": SCHEMA, "disturbed": reason, "machine": seconds, **answer}, file)
    print("disturbed" if reason else "ok")


# The report.


def load(folder):
    import audit

    with open(os.path.join(folder, "campaign.json")) as file:
        campaign = json.load(file)
    blocks = []
    for number in range(campaign["blocks"]):
        path = os.path.join(folder, f"block-{number}.json")
        if not os.path.exists(path):
            sys.exit(f"block {number} is lacking")
        with open(path) as file:
            one = json.load(file)
        if one["campaign"] != audit.identity(campaign) or one["status"] != "ok" or one["block"] != number:
            sys.exit(f"block {number} is not this campaign's")
        blocks.append(one)
    return campaign, blocks


def summarize(blocks):
    import audit_stats

    table = {}
    for at, block in enumerate(blocks):
        for role, samples in block["samples"].items():
            for sample in samples:
                if not sample["warmup"]:
                    for metric, value in sample["metrics"].items():
                        key = (sample["scenario"], sample["operation"], metric)
                        table.setdefault(key, {role: {} for role in ROLES})[role].setdefault(at, []).append(value)
    lines = []
    for (scenario, operation, metric), roles in table.items():
        sides = [list(roles[role].values()) for role in ROLES]
        lines.append({
            "scenario": scenario, "operation": operation, "metric": metric,
            **{role: audit_stats.describe([value for part in side for value in part]) for role, side in zip(ROLES, sides)},
            **{key: value for key, value in audit_stats.compare(*sides, "bytes" if metric in ("bytes", "peak_rss") else "cli_ms").items() if key not in ("before", "after")},
        })
    return lines


def report(args):
    campaign, blocks = load(args.folder)
    lines = summarize(blocks)
    with open(os.path.join(args.folder, "summary.json"), "w") as file:
        json.dump({"campaign": campaign, "rejected": len(glob.glob(os.path.join(args.folder, "block-*.disturbed*.json"))), "lines": lines}, file, indent=1)
    print("| Scenario | Operation | Metric | n | Parent | Candidate | Difference, 95% | Verdict |\n| --- | --- | --- | ---: | ---: | ---: | ---: | --- |")
    for line in lines:
        if ", step" in line["operation"] and not args.steps:
            continue
        unit = 1024 * 1024 if line["metric"] in ("bytes", "peak_rss") else 1
        figures = [line["parent"]["median"], line["candidate"]["median"], line["difference"], *line["ci95"]]
        parent, candidate, by, low, high = (value / unit for value in figures)
        print(f"| {line['scenario']} | {line['operation']} | {line['metric']} | {line['parent']['n']} | {parent:.2f} ± {line['parent']['mad'] / unit:.2f} | {candidate:.2f} ± {line['candidate']['mad'] / unit:.2f} | {by:+.2f} [{low:+.2f}, {high:+.2f}] | {line['verdict']} |")


def main():
    if sys.argv[1:2] == ["inside"]:
        inside_guard()
        what = sys.argv[2]
        turns = int(sys.argv[3]) if len(sys.argv) > 3 else 0
        print(json.dumps({"measure": measured, "compare": compared, "diagnose": lambda: diagnosed(turns), "probe": lambda: probed(turns)}[what]()))
        return
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    one = commands.add_parser("prepare")
    one.add_argument("--writer", required=True)
    one.set_defaults(do=prepare)
    for name, do in (("run", run), ("parity", parity)):
        one = commands.add_parser(name)
        one.add_argument("--parent", required=True)
        one.add_argument("--candidate", required=True)
        one.add_argument("--out", required=True)
        one.add_argument("--blocks", type=int, default=8)
        one.set_defaults(do=do)
    one = commands.add_parser("diagnose")
    one.add_argument("--program", required=True)
    one.add_argument("--out", required=True)
    one.add_argument("--turns", type=int, default=20)
    one.set_defaults(do=diagnose)
    one = commands.add_parser("report")
    one.add_argument("folder")
    one.add_argument("--steps", action="store_true", help="each command of a workflow too")
    one.set_defaults(do=report)
    args = parser.parse_args()
    sys.exit(args.do(args))


if __name__ == "__main__":
    main()
