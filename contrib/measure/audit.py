#!/usr/bin/env python3
"""The performance audit: desktop, service and standalone mode of several
versions, in namespaces of their own. AUDIT.md beside this says how to run it
and what its numbers are. Standard library only; Linux with Hyprland.

    audit.py prepare [--ref HEAD]...     the data, the timer and the seeders
    audit.py run --out DIR [--quick] [--ref HEAD]... [--kind service]...
    audit.py report DIR [--to DIR]
"""

import argparse
import glob
import hashlib
import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

import audit_inside
import audit_stats

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
WORK = os.path.join(ROOT, "target", "audit")
BUILDS = os.path.join(ROOT, "target", "phase481")
REFS = ["v0.11.2", "v2026.12.2", "v2026.12.3", "HEAD"]
KINDS = {"desktop": REFS, "service": REFS[1:], "standalone": REFS[1:]}
COMPILERS = {
    "cargo", "rustc", "rustdoc", "clippy-driver", "cc1", "cc1plus", "ld", "ld.lld", "ld.bfd", "lld", "rust-lld",
    "mold", "clang", "clang++",
}


def sha256(path):
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


# The data: arithmetic on the row's number, no clock and no chance, in words
# SQLite and DuckDB both take. {rows} is the engine's own counter.

WIDE = [f"c{number:02}" for number in range(1, 50)]
TABLES = {
    "customers": (10_000, "id INTEGER PRIMARY KEY, name TEXT NOT NULL, city TEXT NOT NULL",
                  "i, 'Customer ' || i, 'City ' || (i % 50)"),
    "orders": (100_000, "id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL, status TEXT NOT NULL, total_cents INTEGER NOT NULL",
               "i, (i * 7919) % 10000 + 1, CASE i % 4 WHEN 0 THEN 'new' WHEN 1 THEN 'paid' WHEN 2 THEN 'sent' ELSE 'void' END, (i * 37) % 50000 + 100"),
    "events": (1_000_000, "id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, customer_id INTEGER NOT NULL, value INTEGER NOT NULL",
               "i, i % 10, (i * 31) % 10000 + 1, (i * 17) % 1000"),
    "big": (100_000, "id INTEGER PRIMARY KEY, label TEXT NOT NULL, bucket INTEGER NOT NULL", "i, 'row ' || i, i % 10"),
    "wide": (5_000, "id INTEGER PRIMARY KEY, " + ", ".join(f"{name} INTEGER" for name in WIDE),
             "i, " + ", ".join(f"(i * {at}) % 9973" for at in range(1, 50))),
    "texts": (5_000, "id INTEGER PRIMARY KEY, body TEXT NOT NULL, note TEXT",
              "i, replace('" + "x" * 150 + "', 'x', 'row ' || (i % 90000 + 10000) || ' '), CASE WHEN i % 3 = 0 THEN 'noted' END"),
}


def script(engine):
    for name, (count, columns, values) in TABLES.items():
        rows = (
            f"(WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count}) SELECT i FROM n)"
            if engine == "sqlite"
            else f"(SELECT CAST(range AS BIGINT) AS i FROM range(1, {count + 1}))"
        )
        yield f"CREATE TABLE {name} ({columns});\nINSERT INTO {name} SELECT {values} FROM {rows} AS numbers;"
    yield "CREATE INDEX orders_customer ON orders (customer_id);"


def make_data(folder):
    os.makedirs(folder, exist_ok=True)
    database = os.path.join(folder, "audit.sqlite3")
    if not os.path.exists(database):
        half = database + ".part"
        open(half, "w").close()
        with sqlite3.connect(half) as connection:
            connection.executescript("\n".join(script("sqlite")))
        connection.close()
        os.chmod(half, 0o644)
        os.replace(half, database)
    connection = sqlite3.connect(f"file:{database}?mode=ro", uri=True)
    answers = {}
    for name, sql in audit_inside.QUERIES.items():
        cursor = connection.execute(sql)
        columns, rows = [column[0] for column in cursor.description], cursor.fetchall()
        answers[name] = {form: audit_inside.digest(columns, rows, form) for form in ("json", "csv")}
    connection.close()
    with open(os.path.join(folder, "expected.json"), "w") as file:
        json.dump(answers, file, indent=1)
    with open(os.path.join(folder, "duckdb.sql"), "w") as file:
        file.write("\n".join(script("duckdb")))


def make_seed(ref):
    """The seeder, against the version's own crates and its own lock file,
    in the folder its programs were built in."""
    crate = os.path.join(BUILDS, f"seed-{ref}")
    os.makedirs(os.path.join(crate, "src"), exist_ok=True)
    source = os.path.join(BUILDS, ref)
    with open(os.path.join(source, "Cargo.toml")) as file:
        whole = file.read()
    # The same optimisation, and the same forks in place of their crates.
    kept = "\n".join(re.search(rf"^\[{re.escape(table)}\]\n.*?(?=^\[|\Z)", whole, re.M | re.S).group()
                     for table in ("profile.release", "patch.crates-io"))
    with open(os.path.join(crate, "Cargo.toml"), "w") as file:
        file.write(
            '[workspace]\n\n[package]\nname = "audit-seed"\nversion = "0.0.0"\nedition = "2024"\npublish = false\n\n'
            "[features]\nduckdb = []\n\n[dependencies]\n"
            + "".join(f'{name} = {{ path = "{source}/crates/{name}" }}\n' for name in ("tabletist-core", "tabletist-db", "tabletist-access"))
            + 'tokio = { version = "1", features = ["rt-multi-thread"] }\n\n' + kept
        )
    shutil.copy(os.path.join(HERE, "seed.rs"), os.path.join(crate, "src", "main.rs"))
    lock = os.path.join(crate, "Cargo.lock")
    shutil.copy(os.path.join(source, "Cargo.lock"), lock)
    with open(lock) as file:
        pinned = packages(file.read())
    cargo = os.path.expanduser("~/.cargo/bin/cargo")
    manifest = ["--offline", "--manifest-path", os.path.join(crate, "Cargo.toml")]
    subprocess.run([cargo, "metadata", "--format-version", "1", *manifest], check=True, stdout=subprocess.DEVNULL)
    # Cargo adds the seeder and leaves out what it does not use: every
    # package that stays is the one the release was built with.
    with open(lock) as file:
        moved = packages(file.read()) - pinned - {("audit-seed", "0.0.0", "")}
    if moved:
        sys.exit(f"{ref}'s seeder would be built with other packages: {sorted(moved)}")
    features = ["--features", "duckdb"] if ref == "HEAD" else []
    subprocess.run(
        ["nice", cargo, "build", "--release", "-j8", *features, *manifest, "--target-dir", os.path.join(BUILDS, f"build-{ref}")],
        check=True,
    )


def packages(lock):
    return set(re.findall(r'^name = "(.+)"\nversion = "(.+)"(?:\nsource = "(.+)")?', lock, re.M))


def prepare(args):
    data = os.path.join(WORK, "data")
    make_data(data)
    subprocess.run(["cc", "-O2", "-Wall", "-Wextra", "-o", os.path.join(WORK, "clock"), os.path.join(HERE, "clock.c")], check=True)
    for ref in args.ref or REFS[1:]:
        if ref != "v0.11.2":
            make_seed(ref)
    seed = os.path.join(BUILDS, "build-HEAD", "release", "audit-seed")
    duck = os.path.join(data, "audit.duckdb")
    if os.path.exists(seed) and not os.path.exists(duck):
        subprocess.run([seed, "duckdb", os.path.join(data, "duckdb.sql"), duck], check=True)
        os.chmod(duck, 0o644)


# The namespaces.


def programs(ref, manifest, directory=None):
    """A folder of the version's programs, each the file the manifest says."""
    folder = os.path.join(directory or os.path.join(WORK, "programs"), ref)
    os.makedirs(folder, exist_ok=True)
    found = {name: os.path.join(ROOT, one["path"]) for name, one in manifest[ref]["binaries"].items()}
    for name, path in found.items():
        if sha256(path) != manifest[ref]["binaries"][name]["sha256"]:
            sys.exit(f"{path} is not the file the manifest names")
    found["clock"] = os.path.join(WORK, "clock")
    if ref != "v0.11.2":
        found["seed"] = os.path.join(BUILDS, f"build-{ref}", "release", "audit-seed")
    for name, path in found.items():
        copy = os.path.join(folder, name)
        if not os.path.exists(copy) or sha256(copy) != sha256(path):
            shutil.copy(path, copy)
            os.chmod(copy, 0o755)
            if sha256(copy) != sha256(path):
                sys.exit(f"copy of {name} differs from source")
    return folder


def hyprland():
    """The compositor's two sockets: all that is seen of the real runtime folder."""
    found = glob.glob("/run/user/1000/hypr/*/.socket.sock")
    if len(found) != 1:
        sys.exit(f"found {len(found)} Hyprland sockets")
    signature = os.path.basename(os.path.dirname(found[0]))
    said = subprocess.run(
        ["hyprctl", "instances", "-j"], env={**os.environ, "HYPRLAND_INSTANCE_SIGNATURE": signature},
        capture_output=True, text=True, check=True,
    ).stdout
    return signature, next(one["wl_socket"] for one in json.loads(said) if one["instance"] == signature)


def isolated(kind, ref, block, apps, out, quick):
    """The window's and the service's namespace. Only what is named here is
    in it: no home folder, no bus, no keyring, no network."""
    signature, wayland = hyprland()
    runtime = "/run/user/1000"
    marker = os.path.join(WORK, "marker")
    open(marker, "w").close()
    return [
        "bwrap", "--unshare-user", "--unshare-net", "--unshare-ipc", "--unshare-uts", "--die-with-parent", "--new-session",
        "--clearenv",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/bin", "/sbin",
        "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64",
        "--ro-bind", "/etc", "/etc", "--ro-bind", "/sys", "/sys", "--ro-bind", "/proc", "/proc",
        "--dev", "/dev", "--dev-bind", "/dev/dri", "/dev/dri",
        "--tmpfs", "/tmp", "--ro-bind-try", "/var/cache/fontconfig", "/var/cache/fontconfig",
        "--tmpfs", "/home", "--dir", audit_inside.HOME,
        "--perms", "0700", "--tmpfs", runtime,
        "--ro-bind", marker, audit_inside.MARKER,
        "--ro-bind", f"{runtime}/hypr/{signature}", f"{runtime}/hypr/{signature}",
        "--ro-bind", f"{runtime}/{wayland}", f"{runtime}/{wayland}",
        "--ro-bind", apps, "/app", "--ro-bind", HERE, "/audit", "--ro-bind", os.path.join(WORK, "data"), audit_inside.DATA,
        "--bind", out, "/out",
        "--setenv", "PATH", "/usr/bin", "--setenv", "HOME", audit_inside.HOME, "--setenv", "LC_ALL", "C.UTF-8",
        "--setenv", "XDG_RUNTIME_DIR", runtime, "--setenv", "HYPRLAND_INSTANCE_SIGNATURE", signature,
        "--setenv", "WAYLAND_DISPLAY", wayland, "--setenv", "XDG_SESSION_TYPE", "wayland",
        "--setenv", "AUDIT_QUICK", str(int(quick)), "--setenv", "PYTHONDONTWRITEBYTECODE", "1",
        "--chdir", audit_inside.HOME,
        "/usr/bin/python3", "/audit/audit_inside.py", kind, ref, str(block),
    ]


PROFILE = """version = 1
allowed_uids = [1000]

[audit]
days = 30

[connections.shop]
engine = "{engine}"
path = "{path}"
access = "read"
rows = 5000
timeout_secs = 30

[[connections.shop.queries]]
name = "customer_by_id"
revision = 1
title = "A customer"
sql = "SELECT name FROM customers WHERE id = ?"
parameters = [{{ name = "id", type = "integer" }}]
slots = [0]
columns = [{{ name = "name", kind = "{text}" }}]
"""


def jail():
    """The one tree all standalone blocks use. A run leaves nothing in it."""
    kept = glob.glob(os.path.join(WORK, "audit-jail-*"))
    script = os.path.join(HERE, "standalone-jail.sh")
    tree = kept[0] if kept else subprocess.run([script, "--make", WORK], capture_output=True, text=True, check=True).stdout.strip()
    for folder in ("etc/tabletist/standalone/profiles", "srv/tabletist/snapshots", "audit"):
        os.makedirs(os.path.join(tree, folder), mode=0o755, exist_ok=True)
    for name, engine, text in (("audit", "sqlite", "text"), ("duck", "duckdb", "VARCHAR")):
        path = f"{audit_inside.DATA}/audit." + ("sqlite3" if engine == "sqlite" else "duckdb")
        write(os.path.join(tree, f"etc/tabletist/standalone/profiles/{name}.toml"), PROFILE.format(engine=engine, path=path, text=text))
    for name in os.listdir(os.path.join(WORK, "data")):
        source, copy = os.path.join(WORK, "data", name), os.path.join(tree, "srv/tabletist/snapshots", name)
        # Only what changed: writing it all before each block would have the
        # disk still busy with it during the block.
        if not os.path.exists(copy) or sha256(copy) != sha256(source):
            shutil.copy(source, copy)
    shutil.copy(os.path.join(HERE, "audit_inside.py"), os.path.join(tree, "audit"))
    return tree


def write(path, text):
    with open(path, "w") as file:
        file.write(text)
    os.chmod(path, 0o644)


# The machine.


def second():
    """What the machine did in the next second."""
    def busy():
        with open("/proc/stat") as file:
            used = [int(word) for word in file.readline().split()[1:9]]
        return sum(used) - used[3] - used[4], sum(used)

    def compilers():
        count = 0
        for path in glob.glob("/proc/[0-9]*/comm"):
            try:
                with open(path) as file:
                    count += file.read().strip() in COMPILERS
            except OSError:
                pass
        return count

    def pressure(what):
        with open(f"/proc/pressure/{what}") as file:
            return float(re.search(r"avg10=([\d.]+)", file.read()).group(1))

    (used, total), before = busy(), compilers()
    time.sleep(1)
    used_now, total_now = busy()
    with open("/proc/vmstat") as file:
        swapped = int(re.search(r"^pswpin (\d+)", file.read(), re.M).group(1))
    return {
        "compilers": max(before, compilers()),
        "cpus_busy": round((used_now - used) / max(1, total_now - total) * os.cpu_count(), 2),
        "cpu_pressure": pressure("cpu"), "memory_pressure": pressure("memory"), "io_pressure": pressure("io"),
        "swapped_in": swapped, "temperature_c": temperature(),
    }


def temperature():
    for folder in glob.glob("/sys/class/hwmon/hwmon*"):
        with open(f"{folder}/name") as file:
            if file.read().strip() == "k10temp":
                with open(f"{folder}/temp1_input") as degrees:
                    return int(degrees.read()) / 1000
    return None


def wait_quiet(limit):
    began, calm = time.monotonic(), 0
    while calm < 3:
        now = second()
        calm = calm + 1 if not now["compilers"] and now["cpus_busy"] < 2.5 and not now["memory_pressure"] else 0
        if time.monotonic() - began > limit:
            sys.exit("the machine was not quiet in time: run the same command again to go on")
    return time.monotonic() - began


def tabletist_runs():
    """A Tabletist that is open would have its windows moved by the harness."""
    for path in glob.glob("/proc/[0-9]*/comm"):
        try:
            with open(path) as file:
                if file.read().strip() == "tabletist":
                    return path.split("/")[2]
        except OSError:
            pass
    return None


def host():
    def said(*command):
        return subprocess.run(command, capture_output=True, text=True).stdout.strip()

    with open("/proc/cpuinfo") as file:
        cpu = re.search(r"model name\s*: (.+)", file.read()).group(1)
    return {
        "cpu": cpu, "cpus": os.cpu_count(), "memory_bytes": os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES"),
        "kernel": os.uname().release, "python": sys.version.split()[0],
        "packages": said("pacman", "-Q", "hyprland", "mesa", "grim", "gnome-keyring", "sqlite").splitlines(),
        "power_profile": said("powerprofilesctl", "get"),
    }


# The run.


def campaign_of(args, manifest):
    """What a run is of: its plan, its programs, its data, its tools and its
    machine. A block belongs to the campaign whose whole text it was run by."""
    plan = {kind: [ref for ref in KINDS[kind] if ref in (args.ref or REFS)] for kind in args.kind or KINDS}
    plan = {kind: refs for kind, refs in plan.items() if refs}
    if not plan or args.blocks < 1:
        sys.exit("nothing to run: no version has what was asked for")
    refs = [ref for ref in REFS if any(ref in of for of in plan.values())]
    if absent := [ref for ref in refs if ref not in manifest]:
        sys.exit(f"not in the manifest yet: {', '.join(absent)}")
    for ref in refs:
        needed = {"tabletist"} | ({"tabletist-cli"} if ref != "v0.11.2" else set())
        if absent := needed - set(manifest[ref]["binaries"]):
            sys.exit(f"the manifest has no {', '.join(sorted(absent))} of {ref}")
    data = os.path.join(WORK, "data")
    tools = ("audit.py", "audit_inside.py", "audit_stats.py", "measure.py", "clock.c", "seed.rs", "standalone-jail.sh", "private-bus.conf")
    return {
        "schema": "tabletist-audit/1", "quick": args.quick, "blocks": args.blocks, "plan": plan,
        "placement": "fresh tmpfs" if args.tmpfs else "reused disk",
        "versions": {ref: {"commit": manifest[ref]["commit"], "binaries": {name: one["sha256"] for name, one in manifest[ref]["binaries"].items()}} for ref in refs},
        "data": {name: sha256(os.path.join(data, name)) for name in sorted(os.listdir(data))},
        "tools": {name: sha256(os.path.join(HERE, name)) for name in tools},
        "thresholds": {name: list(of) for name, of in audit_stats.THRESHOLDS.items()}, "host": host(),
    }


def identity(campaign):
    return hashlib.sha256(json.dumps(campaign, sort_keys=True).encode()).hexdigest()


def begin(folder, campaign):
    """Starts the campaign in `folder`, or goes on with the very same one."""
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "campaign.json")
    if os.path.exists(path):
        with open(path) as file:
            there = json.load(file)
        if there != campaign:
            other = [key for key in campaign if there.get(key) != campaign[key]]
            sys.exit(f"{folder} holds another campaign ({', '.join(other)} differ): give a new folder")
    elif os.listdir(folder):
        sys.exit(f"{folder} is not empty and holds no campaign")
    else:
        keep(path, campaign)
    return identity(campaign)


def keep(path, what):
    """Writes a new file, whole or not at all, and never over another."""
    half = path + ".part"
    with open(half, "w") as file:
        json.dump(what, file, indent=1)
    os.link(half, path)
    os.unlink(half)


def rejected_path(folder, name, status):
    number = 1
    while os.path.exists(path := os.path.join(folder, f"{name}.{status}{number}.json")):
        number += 1
    return path


def one_block(kind, ref, block, manifest, campaign, args):
    if not args.tmpfs:
        return measure_block(kind, ref, block, manifest, campaign, args, None)
    # Reuse the fixtures, but give every block fresh executable mappings.
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="tabletist-audit-") as folder:
        if subprocess.check_output(["stat", "-f", "-c", "%T", folder], text=True).strip() != "tmpfs":
            sys.exit("--tmpfs requires /tmp on tmpfs")
        return measure_block(kind, ref, block, manifest, campaign, args, folder)


def measure_block(kind, ref, block, manifest, campaign, args, directory):
    if running := tabletist_runs():
        sys.exit(f"a Tabletist is open (process {running}): close it first")
    apps = programs(ref, manifest, directory)
    waited = 0 if args.quick else wait_quiet(args.patience)
    if kind == "standalone":
        command = [
            os.path.join(HERE, "standalone-jail.sh"), jail(), apps, "env", f"AUDIT_QUICK={int(args.quick)}",
            "/usr/bin/python3", "-B", "/audit/audit_inside.py", kind, ref, str(block),
        ]
    else:
        command = isolated(kind, ref, block, apps, args.out, args.quick)
    seconds, over = [], threading.Event()

    def watch():
        while not over.is_set():
            seconds.append(second())

    watcher = threading.Thread(target=watch)
    watcher.start()
    began = time.monotonic()
    try:
        done = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=900)
        code, said, errors = done.returncode, done.stdout, done.stderr
    except subprocess.TimeoutExpired as late:
        code, said, errors = "timed out", "", (late.stderr or b"").decode(errors="replace")
    finally:
        took = time.monotonic() - began
        over.set()
        watcher.join()
    status, reason, answer = "ok", audit_stats.disturbed(seconds), {"samples": [], "facts": {}}
    if code == 0:
        answer = json.loads(said)
        if reason:
            status = "disturbed"
    else:
        status, reason = "failed", f"{code}: {errors[-2500:]}"
    return {
        "schema": "tabletist-audit/1", "campaign": campaign, "kind": kind, "ref": ref, "commit": manifest[ref]["commit"], "block": block,
        "quick": args.quick, "status": status, "reason": reason, "waited_s": round(waited, 1), "took_s": round(took, 1),
        "binaries": {name: one["sha256"] for name, one in manifest[ref]["binaries"].items()},
        "machine": seconds, **answer,
    }


def run(args):
    with open(args.manifest) as file:
        manifest = json.load(file)
    args.out = os.path.abspath(args.out)
    campaign = campaign_of(args, manifest)
    mark = begin(args.out, campaign)
    for block in range(campaign["blocks"]):
        for kind, refs in campaign["plan"].items():
            for place in audit_stats.balanced_order(len(refs), block):
                name = f"{kind}-{refs[place]}-{block}"
                path = os.path.join(args.out, f"{name}.json")
                if os.path.exists(path):
                    continue
                for _ in range(3):
                    result = one_block(kind, refs[place], block, manifest, mark, args)
                    counts = result["status"] == "ok" or args.quick and result["status"] == "disturbed"
                    keep(path if counts else rejected_path(args.out, name, result["status"]), result)
                    print(f"{name}: {result['status']}, {result['took_s']:.0f} s, waited {result['waited_s']:.0f} s"
                          + (f": {result['reason'][-1500:]}" if result["reason"] else ""), flush=True)
                    # A failure is a fault to look at, not the machine's noise.
                    if counts or result["status"] == "failed":
                        break
                if not counts:
                    sys.exit(f"{name} did not come to a result: see {args.out}, then run the same command again")


# The report.

COMPARED = {"desktop": [("v0.11.2", "HEAD"), ("v2026.12.3", "HEAD")]}
COMPARED["service"] = COMPARED["standalone"] = [("v2026.12.2", "HEAD"), ("v2026.12.3", "HEAD")]


def kind_of(metric, scenario):
    if metric in ("pss", "pss_gpu", "rss", "private", "gpu", "peak_rss", "bytes"):
        return "bytes"
    if metric in ("idle_cpu_percent", "per_second", "key_ms"):
        return {"idle_cpu_percent": "cpu_percent"}.get(metric, metric)
    if metric.endswith("_ms"):
        return "startup_ms" if scenario.startswith("start, ") else "cli_ms"
    return None


def reported(metrics):
    """A sample's metrics without those its blocks keep but that do not hold:
    wakeups, which go wrong when a thread ends between the two readings, and
    the peak of a live process (it has `rss`), which the kernel can report
    lower later on. An ended command's peak stays."""
    left_out = {"wakeups_per_s"} | ({"peak_rss"} if "rss" in metrics else set())
    return {name: value for name, value in metrics.items() if value is not None and name not in left_out}


def summarize(blocks):
    """{kind, scenario, operation, metric}: each version's figures, and the
    comparisons agreed beforehand."""
    table = {}
    for one in blocks:
        for sample in one["samples"]:
            if not sample["warmup"]:
                for metric, value in reported(sample["metrics"]).items():
                    key = (one["kind"], sample["scenario"], sample["operation"], metric)
                    table.setdefault(key, {}).setdefault(one["ref"], {}).setdefault(one["block"], []).append(value)
    lines = []
    for (kind, scenario, operation, metric), refs in table.items():
        line = {"kind": kind, "scenario": scenario, "operation": operation, "metric": metric, "versions": {}, "comparisons": []}
        for ref in REFS:
            if ref in refs:
                line["versions"][ref] = audit_stats.describe([value for block in refs[ref].values() for value in block])
        of = kind_of(metric, scenario)
        for before, after in COMPARED[kind]:
            if of and before in refs and after in refs:
                found = audit_stats.compare(list(refs[before].values()), list(refs[after].values()), of)
                line["comparisons"].append({"from": before, "to": after, **found})
        lines.append(line)
    return lines


def shown(metric, value):
    if kind_of(metric, "") == "bytes":
        return f"{value / audit_stats.MIB:.1f} MiB" if value >= audit_stats.MIB else f"{value:,.0f} B"
    if metric.endswith("_ms"):
        return f"{value:.2f} ms" if value < 20 else f"{value:.1f} ms"
    return f"{value:.2f}"


def markdown(lines, blocks, rejected, quick):
    refs = [ref for ref in REFS if any(ref in line["versions"] for line in lines)]
    said = ["# Performance audit: " + ("PILOT, no result" if quick else "results"), "", f"{len(blocks)} blocks counted, {len(rejected)} not.", ""]
    said += [f"- {one['kind']} {one['ref']} block {one['block']}: {one['status']}, {(one['reason'] or '')[:200]}" for one in rejected]
    said += ["", "Medians, with the median absolute deviation. A verdict's interval is over few blocks: read it as exploratory.", ""]
    for scenario in dict.fromkeys((line["kind"], line["scenario"]) for line in lines):
        said += [f"## {scenario[1]}" + ("" if scenario[0] != "service" else " (service blocks)"), ""]
        said += ["| Operation | Metric | n | " + " | ".join(refs) + " | Change | Verdict |", "| --- | --- | ---: |" + " ---: |" * len(refs) + " --- | --- |"]
        for line in lines:
            if (line["kind"], line["scenario"]) != scenario:
                continue
            cells = []
            for ref in refs:
                one = line["versions"].get(ref)
                cells.append(f"{shown(line['metric'], one['median'])} ± {shown(line['metric'], one['mad'])}" if one else "")
            count = "/".join(str(line["versions"][ref]["n"]) for ref in refs if ref in line["versions"])
            change = [
                f"{one['from']}: {'+' if one['difference'] >= 0 else '−'}{shown(line['metric'], abs(one['difference']))}"
                + (f" ({one['relative']:+.1%})" if one["relative"] is not None else "") for one in line["comparisons"]
            ]
            said.append(f"| {line['operation']} | {line['metric']} | {count} | " + " | ".join(cells)
                        + f" | {'<br>'.join(change)} | {'<br>'.join(one['verdict'] for one in line['comparisons'])} |")
        said.append("")
    return "\n".join(said)


def load(folder, pilot=False):
    """The campaign in `folder`: its blocks, each planned one once and no
    other, and the attempts that do not count."""
    with open(os.path.join(folder, "campaign.json")) as file:
        campaign = json.load(file)
    if campaign["quick"] and not pilot:
        sys.exit(f"{folder} is a pilot: it has no result")
    mark = identity(campaign)
    blocks, rejected = {}, []
    for path in sorted(glob.glob(os.path.join(folder, "*.json"))):
        name = os.path.basename(path)
        if name in ("campaign.json", "summary.json"):
            continue
        with open(path) as file:
            one = json.load(file)
        key = (one["kind"], one["ref"], one["block"])
        own = f"{one['kind']}-{one['ref']}-{one['block']}"
        if one["campaign"] != mark:
            sys.exit(f"{name} is of another campaign")
        if one["status"] != "ok" and not (pilot and one["status"] == "disturbed") or name != f"{own}.json":
            if name == f"{own}.json" or one["status"] == "ok":
                sys.exit(f"{name} is not what its name says: {own}, {one['status']}")
            rejected.append(one)
            continue
        if one["quick"] != campaign["quick"]:
            sys.exit(f"{name} is a pilot's block")
        version = campaign["versions"].get(one["ref"])
        if not version or one["commit"] != version["commit"] or one["binaries"] != version["binaries"] or not one["binaries"]:
            sys.exit(f"{name} ran other programs than the campaign's")
        if key in blocks:
            sys.exit(f"{own} is there twice")
        blocks[key] = one
    planned = {(kind, ref, block) for kind, refs in campaign["plan"].items() for ref in refs for block in range(campaign["blocks"])}
    if set(blocks) != planned:
        lacking, more = sorted(planned - set(blocks)), sorted(set(blocks) - planned)
        sys.exit(f"the campaign is not complete: {len(lacking)} blocks lacking {lacking[:5]}, {len(more)} not planned {more[:5]}")
    return campaign, list(blocks.values()), rejected


def report(args):
    campaign, blocks, rejected = load(args.folder, args.pilot)
    lines = summarize(blocks)
    to = args.to or args.folder
    with open(os.path.join(to, "summary.json"), "w") as file:
        json.dump({"campaign": campaign, "rejected": [{key: one[key] for key in ("kind", "ref", "block", "status", "reason")} for one in rejected],
                   "facts": {f"{one['kind']}, {one['ref']}": one["facts"] for one in blocks if one["facts"]}, "lines": lines}, file, indent=1)
    with open(os.path.join(to, "summary.md"), "w") as file:
        file.write(markdown(lines, blocks, rejected, campaign["quick"]))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(required=True)
    one = commands.add_parser("prepare")
    one.add_argument("--ref", action="append", choices=REFS)
    one.set_defaults(do=prepare)
    one = commands.add_parser("run")
    one.add_argument("--out", required=True)
    one.add_argument("--tmpfs", action="store_true", help="copy programs to fresh tmpfs files for each block")
    one.add_argument("--manifest", default=os.path.join(BUILDS, "manifest.json"))
    one.add_argument("--ref", action="append", choices=REFS)
    one.add_argument("--kind", action="append", choices=list(KINDS))
    one.add_argument("--blocks", type=int, default=4)
    one.add_argument("--patience", type=float, default=1800, help="seconds to wait for a quiet machine")
    one.add_argument("--quick", action="store_true", help="a pilot: few samples, no quiet machine, no result")
    one.set_defaults(do=run)
    one = commands.add_parser("report")
    one.add_argument("folder")
    one.add_argument("--to", help="where summary.json and summary.md go (default: FOLDER)")
    one.add_argument("--pilot", action="store_true", help="read a --quick run, to check the tools")
    one.set_defaults(do=report)
    args = parser.parse_args()
    args.do(args)


if __name__ == "__main__":
    main()
