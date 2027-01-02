#!/usr/bin/env python3
"""The audit's scenarios, run by audit.py inside a namespace of their own.

    audit_inside.py desktop|service|standalone REF BLOCK

Prints one JSON object: {"samples": [...], "facts": {...}}. A sample is a
scenario, an operation, whether it is a warm-up, and its metrics. Everything
an operation answered is checked after its clock stopped; a wrong answer ends
the block, and is never a fast sample.
"""

import concurrent.futures
import csv
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import time

APP = "/app/tabletist"
CLI = "/app/tabletist-cli"
HOME = "/home/audit"
MARKER = "/run/user/1000/tabletist-audit"
DATA = "/srv/tabletist/snapshots"
DATABASE = f"{DATA}/audit.sqlite3"
QUICK = os.environ.get("AUDIT_QUICK") == "1"
LAUNCHES = 2 if QUICK else 5
REPEATS = 2 if QUICK else 8
IDLE = 2 if QUICK else 5

samples = []
facts = {}


class Wrong(Exception):
    """An answer, a key or a process that is not what it has to be."""


def add(scenario, operation, warmup=False, **metrics):
    samples.append({"scenario": scenario, "operation": operation, "warmup": warmup, "metrics": metrics})


# Queries. The expected rows come from Python's sqlite3, never from Tabletist.

QUERIES = {
    "SELECT 1": "SELECT 1 AS one",
    "point lookup": "SELECT id, name FROM customers WHERE id = 4242",
    "page of 100": "SELECT id, label, bucket FROM big WHERE id > 50000 ORDER BY id LIMIT 100",
    "10 rows": "SELECT id, label, bucket FROM big ORDER BY id LIMIT 10",
    "100 rows": "SELECT id, label, bucket FROM big ORDER BY id LIMIT 100",
    "1,000 rows": "SELECT id, label, bucket FROM big ORDER BY id LIMIT 1000",
    "5,000 rows": "SELECT id, label, bucket FROM big ORDER BY id LIMIT 5000",
    "200 wide rows": "SELECT * FROM wide ORDER BY id LIMIT 200",
    "50 long texts": "SELECT id, body, note FROM texts ORDER BY id LIMIT 50",
    "LIKE scan": "SELECT count(*) AS n FROM customers WHERE name LIKE '%99%'",
    "aggregate of 1,000,000": "SELECT kind, count(*) AS n, sum(value) AS total FROM events GROUP BY kind ORDER BY kind",
    "join and group": "SELECT c.city, count(*) AS n, sum(o.total_cents) AS cents FROM orders o "
    "JOIN customers c ON c.id = o.customer_id WHERE o.status = 'paid' "
    "GROUP BY c.city ORDER BY cents DESC, c.city LIMIT 20",
    "window function": "SELECT id, customer_id, row_number() OVER (PARTITION BY customer_id ORDER BY id) AS place "
    "FROM orders ORDER BY id LIMIT 100",
}


def digest(columns, rows, form="json"):
    """Exact, nothing rounded. An integer and the same digits as text are one:
    CSV has only text, and DuckDB writes a wide sum as text. A NULL is a null
    in JSON and an empty field in CSV. The data has no fractions."""
    null = "" if form == "csv" else None
    for row in rows:
        for value in row:
            if value is not None and type(value) not in (int, str):
                raise Wrong(f"an unexpected {type(value).__name__} in an answer: {value!r}")
    text = json.dumps([list(columns), [[null if value is None else str(value) for value in row] for row in rows]])
    return [len(rows), hashlib.sha256(text.encode()).hexdigest()]


def answer(text, form):
    """An answer's columns and rows, as written."""
    if form == "csv":
        columns, *rows = csv.reader(io.StringIO(text))
        return columns, rows
    said = json.loads(text)
    if said["truncated"]:
        raise Wrong(f"cut short: {said.get('truncated_by')}")
    return [column["name"] for column in said["columns"]], said["rows"]


# Commands.


def clocked(command, name="out"):
    """One command through clock.c: its figures, its stdout and its stderr."""
    out = f"/tmp/{name}"
    done = subprocess.run(["/app/clock", out, *command], capture_output=True, text=True, check=True)
    with open(out, encoding="utf-8") as said, open(out + ".err", encoding="utf-8") as errors:
        return json.loads(done.stdout), said.read(), errors.read()


def asked(command, check=None, code=0, name="out"):
    figures, said, errors = clocked(command, name)
    got = figures.pop("exit")
    if got != code:
        raise Wrong(f"{command}: exit {got}, not {code}: {errors[-400:]} {said[-400:]}")
    if check and not check(errors if code else said):
        raise Wrong(f"{command}: a wrong answer: {said[:400]} {errors[:200]}")
    return figures


def holds(*words):
    return lambda said: bool(json.loads(said)) and all(word in said for word in words)


def expected():
    with open(f"{DATA}/expected.json") as file:
        return json.load(file)


def query(lead, connection, name, form="json"):
    want = expected()[name][form]
    command = [*lead, "query", connection, QUERIES[name], "--limit", "5000", "--format", form]
    return command, lambda said: digest(*answer(said, form), form) == want


def operations(lead, connection, published, duckdb=False):
    """Every command that reads, with what its answer has to say."""
    js = ["--format", "json"]
    return {
        "help --json": ([*lead, "help", "--json"], holds("query", "describe", "--limit")),
        "connections": ([*lead, "connections", *js], holds(connection)),
        "capabilities": ([*lead, "capabilities", connection, *js], holds("5000")),
        "schemas": ([*lead, "schemas", connection, *js], holds("main")),
        "tables": ([*lead, "tables", connection, *js], holds("customers", "events", "wide")),
        "describe": ([*lead, "describe", connection, "orders", *js], holds("total_cents", "customer_id")),
        "describe, 50 columns": ([*lead, "describe", connection, "wide", *js], holds("c01", "c49")),
        "search": ([*lead, "search", connection, "customer", *js], holds("customers", "customer_id") if not duckdb else holds("customers", "not_supported")),
        "queries": ([*lead, "queries", published, *js], holds("customer_by_id")),
        "run published": (
            [*lead, "run", published, "customer_by_id", "--param", "id=4242", *js],
            lambda said: json.loads(said)["rows"] == [["Customer 4242"]],
        ),
        **{f"query: {name}": query(lead, connection, name) for name in QUERIES if not (duckdb and name == "window function")},
        **{f"query: {name}, CSV": query(lead, connection, name, "csv")
           for name in ("SELECT 1", "50 long texts", "1,000 rows", "5,000 rows")},
    }


def local(lead, scenario):
    """What needs no connection, and the oldest release has too."""
    cases = {"--version": [*lead, "--version"], "--help": [*lead, "--help"]}
    for turn in range(REPEATS + 1):
        for name, command in cases.items():
            add(scenario, name, turn == 0, **asked(command, lambda said: "abletist" in said))


def workflows(lead, connection, published, duckdb):
    js = ["--format", "json"]
    every = operations(lead, connection, published, duckdb)
    wrong = [*lead, "query", connection, "SELECT missing FROM customers", *js]
    pick = lambda *names: [(*every[name], 0) for name in names]
    return {
        "orient": pick("connections", "capabilities", "schemas", "tables", "describe", "describe, 50 columns"),
        "investigate": pick("search", "describe", "query: point lookup", "query: join and group", "query: page of 100"),
        "published": pick("queries", "run published", "run published", "run published"),
        "recover": [(wrong, lambda said: "error" in json.loads(said.splitlines()[-1]), None),
                    *pick("describe", "query: point lookup")],
    }


def refused(command, check, name="out"):
    """A call that is to be refused, whatever its code."""
    figures, _, errors = clocked(command, name)
    if figures.pop("exit") == 0 or not check(errors):
        raise Wrong(f"{command}: was not refused: {errors[:300]}")
    return figures


def doctor(scenario, lead):
    """It has to find all well. The report names paths: none of it is kept."""
    command = [*lead, "doctor", "--format", "json"]
    for turn in range(REPEATS + 1):
        add(scenario, "doctor", turn == 0, **asked(command, lambda said: json.loads(said)["status"] == "ready"))


def commands(scenario, lead, connection, published, duckdb=False):
    doctor(scenario, lead)
    every = operations(lead, connection, published, duckdb)
    for turn in range(REPEATS + 1):
        # One after another in turn, so that the machine's drift meets all.
        for name, (command, check) in every.items():
            add(scenario, name, turn == 0, **asked(command, check))
    for turn in range(3 if QUICK else 5):
        for name, steps in workflows(lead, connection, published, duckdb).items():
            began, each = time.perf_counter(), []
            for number, (command, check, code) in enumerate(steps, 1):
                one = refused(command, check) if code is None else asked(command, check)
                add(scenario, f"workflow: {name}, step {number}", turn == 0, wall_ms=one["wall_ms"])
                each.append(one)
            add(
                scenario, f"workflow: {name}", turn == 0,
                # With the checks between the commands, as an agent reads too.
                wall_ms=(time.perf_counter() - began) * 1000,
                commands_ms=sum(one["wall_ms"] for one in each),
                cpu_ms=sum(one["cpu_ms"] for one in each),
                bytes=sum(one["bytes"] for one in each),
                peak_rss=max(one["peak_rss"] for one in each),
            )
    readers(scenario, lead, connection)


def readers(scenario, lead, connection):
    """The same reads by one reader in turn and by four at once."""
    command, check = query(lead, connection, "100 rows")
    total = 16 if QUICK else 64

    def reader(number, count):
        return [asked(command, check, name=f"reader-{number}") for _ in range(count)]

    for at_once in (1, 4):
        began = time.perf_counter()
        with concurrent.futures.ThreadPoolExecutor(at_once) as pool:
            each = [one for part in pool.map(reader, range(at_once), [total // at_once] * at_once) for one in part]
        took = time.perf_counter() - began
        name = f"{at_once} reader{'s' if at_once > 1 else ''}"
        add(scenario, name, per_second=total / took)
        for one in each:
            add(scenario, f"{name}, a call", wall_ms=one["wall_ms"])


def direct():
    """The same SQL through sqlite3's own shell: what SQLite alone costs."""
    for turn in range(REPEATS + 1):
        for name in ("SELECT 1", "point lookup", "5,000 rows", "aggregate of 1,000,000", "join and group"):
            want = expected()[name]["csv"]
            command = ["/usr/bin/sqlite3", "-readonly", "-csv", "-header", DATABASE, QUERIES[name]]
            check = lambda said, want=want: digest(*answer(said, "csv"), "csv") == want
            add("sqlite3 shell", f"query: {name}", turn == 0, **asked(command, check))


# The window. Everything below runs under the real compositor.


def cpu_ms(pid):
    """What the process has used, its ended threads too, to the nanosecond:
    its CPU-time clock (clock_getcpuclockid(3))."""
    return time.clock_gettime_ns((~pid << 3) | 2) / 1e6


def status(pid, field):
    with open(f"/proc/{pid}/status") as file:
        return int(next(line for line in file if line.startswith(field + ":")).split()[1])


def memory(pid):
    of = m.memory_of(pid)
    gpu = sum(of["gpu"].values())
    return {
        "rss": of["rss"], "pss": of["pss"], "private": of["private"], "gpu": gpu, "pss_gpu": of["pss"] + gpu,
        "peak_rss": status(pid, "VmHWM") * 1024, "threads": status(pid, "Threads"),
    }


def idle(pid):
    def switches():
        total = 0
        for task in os.listdir(f"/proc/{pid}/task"):
            with open(f"/proc/{pid}/task/{task}/status") as file:
                total += int(next(line for line in file if line.startswith("voluntary_ctxt")).split()[1])
        return total

    time.sleep(1)
    cpu, woken, began = cpu_ms(pid), switches(), time.monotonic()
    time.sleep(IDLE)
    took = time.monotonic() - began
    return {"idle_cpu_percent": (cpu_ms(pid) - cpu) / took / 10, "wakeups_per_s": (switches() - woken) / took, **memory(pid)}


def wipe():
    for name in os.listdir(HOME):
        path = os.path.join(HOME, name)
        shutil.rmtree(path) if os.path.isdir(path) else os.remove(path)


def configure(on_launch, count=1):
    folder = f"{HOME}/.config/tabletist"
    os.makedirs(folder, mode=0o700, exist_ok=True)
    with open(f"{folder}/settings.toml", "w") as file:
        file.write(f'[startup]\non_launch = "{on_launch}"\n\n[updates]\ncheck = "never"\n')
    if not os.path.exists(f"{folder}/connections.toml"):
        with open(f"{folder}/connections.toml", "w") as file:
            file.write("version = 3\n")
            for number in range(1, count + 1):
                file.write(
                    f'\n[[connections]]\nid = "audit{number}"\nname = "Audit {number}"\nenvironment = "dev"\n'
                    f'read_only = true\ndriver = "sqlite"\nsqlite_path = "{DATABASE}"\n'
                )


class Window:
    def __init__(self, hypr, *arguments):
        self.hypr = hypr
        self.launch = m.Launch(hypr, [APP, *arguments])

    def __enter__(self):
        try:
            self.first = self.launch.wait_window() * 1000
            self.settled = self.launch.wait_settled() * 1000
            self.pid = self.launch.app_pid()
        except BaseException:
            self.launch.close()
            raise
        return self

    def __exit__(self, *_):
        self.launch.close()

    def shot(self, name):
        subprocess.run(["grim", "-T", self.launch.identifier, f"/out/{name}.png"], env=self.hypr.env, check=True)

    def press(self, mods, key):
        self.launch.send(mods, key)

    def type(self, text):
        shifted = {"(": "9", ")": "0", "*": "8", "_": "minus"}
        for char in text:
            if char in shifted:
                self.press("SHIFT", shifted[char])
            else:
                self.press("", m.KEY_NAMES.get(char, char))
            time.sleep(0.03)

    def rest(self):
        """Until the picture holds still: what the next key is to change."""
        self.launch.captures, self.launch.window_at = [], time.monotonic()
        self.launch.wait_settled()
        return self.launch.captures[-1][1]

    def timed(self, mods, key):
        """From a key to the end of the first capture of the picture that then
        stays. A capture waits for a frame, so its end is when the picture was
        surely there; its start can come before the picture did. A picture
        that never changes is a key that did nothing."""
        before, began = self.rest(), time.monotonic()
        self.press(mods, key)
        captures = []
        while time.monotonic() < began + 15:
            seen = m.capture(self.hypr, self.launch.identifier)
            at = time.monotonic()
            if captures or seen != before:
                captures.append((at, seen))
                settled = m.settled_at(captures, began)
                if settled is not None:
                    if seen == before:
                        raise Wrong(f"{mods}+{key} changed nothing that stayed")
                    return (settled - began) * 1000
        raise Wrong(f"{mods}+{key} changed nothing")

    def open(self, table):
        self.press("CTRL", "p")
        time.sleep(0.3)
        self.type(table)
        time.sleep(0.3)
        return self.timed("", "Return")


def startup(hypr, ref, block):
    for state in ("fresh", "initialized", "demo", "restored"):
        wipe()
        arguments = ["--demo"] if state == "demo" else []
        if state == "initialized":
            configure("connections", 12)
        if state == "restored":
            configure("conn:audit1")
            with Window(hypr) as window:
                for table in ("customers", "orders", "big"):
                    window.open(table)
            configure("restore")
        for turn in range(LAUNCHES + 1):
            if state in ("fresh", "demo"):
                wipe()
            with Window(hypr, *arguments) as window:
                metrics = {"cpu_ms": cpu_ms(window.pid), **memory(window.pid)}
                add(f"start, {state}", "launch", turn == 0, first_frame_ms=window.first, settled_ms=window.settled, **metrics)
                if turn == LAUNCHES and block < 3:
                    add(f"idle, {state}", "after settling", **idle(window.pid))
                if turn == LAUNCHES and block == 0:
                    window.shot(f"{ref}-{state}")
        if state == "restored":
            with open(f"{HOME}/.local/state/tabletist/session.json") as file:
                session = json.load(file)
            kept = json.dumps(session)
            if not all(f'"{table}"' in kept for table in ("customers", "orders", "big")):
                raise Wrong(f"the tabs were not restored: {kept[:600]}")


def browse(hypr, ref, block):
    """Tables, pages, structure, a wide grid, SQL, then tabs and connections
    opened and closed again and again, with what is kept after it."""
    wipe()
    configure("conn:audit1")
    scenario = "browsing"
    with Window(hypr) as window:
        keep = lambda name: add("memory, browsing", name, **memory(window.pid))
        keep("connected")
        for turn in range(2 if QUICK else 4):
            add(scenario, "open a table", turn == 0, key_ms=window.open("big"))
            for _ in range(3):
                add(scenario, "next page of 1,000", turn == 0, key_ms=window.timed("CTRL ALT", "Right"))
            if block == 0 and turn == 0:
                window.shot(f"{ref}-page")
            add(scenario, "show the structure", turn == 0, key_ms=window.timed("", "s"))
            if block == 0 and turn == 0:
                window.shot(f"{ref}-structure")
            add(scenario, "close the tab", turn == 0, key_ms=window.timed("CTRL", "w"))
            add(scenario, "open 50 columns", turn == 0, key_ms=window.open("wide"))
            if block == 0 and turn == 0:
                window.shot(f"{ref}-wide")
            window.press("CTRL", "w")
        keep("tables closed")
        for turn in range(1 if QUICK else 2):
            for name, text in (
                ("aggregate of 1,000,000", "select kind, sum(value) from events group by kind"),
                ("first 1,000 of 100,000", "select id, label, bucket from big"),
            ):
                window.press("CTRL", "t")
                time.sleep(0.5)
                window.type(text)
                add(scenario, f"run: {name}", key_ms=window.timed("CTRL", "Return"))
                if block == 0 and turn == 0:
                    window.shot(f"{ref}-sql-{name.split()[0]}")
            window.press("", "Escape")
            time.sleep(0.3)
            add(scenario, "load all 100,000 rows", key_ms=window.timed("", "a"))
            if turn == 0:
                keep("100,000 rows loaded")
                if block == 0:
                    window.shot(f"{ref}-rows")
            for _ in range(2):
                window.press("CTRL", "w")
                window.rest()
        keep("results closed")
        for _ in range(3 if QUICK else 15):
            window.open("big")
            window.press("CTRL", "w")
            time.sleep(0.2)
        window.rest()
        keep("more tabs opened and closed")
        window.timed("CTRL SHIFT", "w")
        keep("connection closed")
        if block == 0:
            window.shot(f"{ref}-closed")


def desktop(ref, block):
    local([APP], "desktop program")
    hypr = m.Hyprland()
    with m.stage(hypr):
        startup(hypr, ref, block)
        if block < 2:
            browse(hypr, ref, block)


def serving():
    """The processes of /app/tabletist here that serve in the background."""
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if os.readlink(f"/proc/{pid}/exe") == APP:
                with open(f"/proc/{pid}/cmdline", "rb") as file:
                    if b"serve" in file.read().split(b"\0"):
                        found.append(int(pid))
        except OSError:
            pass
    return found


def new_keyring():
    """One of the block's own, unlocked, with a password that guards nothing."""
    daemon = subprocess.Popen(
        ["gnome-keyring-daemon", "--foreground", "--unlock", "--components=secrets"],
        stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    daemon.stdin.write(b"audit")
    daemon.stdin.close()
    time.sleep(1.5)
    return daemon


def end(process):
    if process:
        process.terminate()
        process.wait(10)


def service(ref, block):
    """The same approved profile served by the window, then by the service."""
    keyring = None

    def seeded():
        """A home and a keyring that have never been used, with the same
        connections and grants."""
        nonlocal keyring
        end(keyring)
        wipe()
        keyring = new_keyring()
        subprocess.run(["/app/seed", "profile", DATABASE], check=True, stdout=sys.stderr)

    js = ["--format", "json"]
    state = lambda word: lambda said: f'"{word}"' in json.dumps(json.loads(said))

    def stopped():
        asked([APP, "service", "status", *js], state("stopped"))
        deadline = time.monotonic() + 10
        while serving():
            if time.monotonic() > deadline:
                raise Wrong("the service did not go")
            time.sleep(0.01)

    hypr = m.Hyprland()
    with m.stage(hypr):
        # Off and on each in a home of its own, at its first window and with
        # no call before, so that the setting is all that differs.
        seeded()
        settings = f"{HOME}/.config/tabletist/settings.toml"
        with open(settings) as file:
            enabled = file.read()
        if enabled.count("enabled = true") != 1:
            raise Wrong("the seeder's settings are not as expected")
        with open(settings, "w") as file:
            file.write(enabled.replace("enabled = true", "enabled = false"))
        with Window(hypr) as window:
            stopped()
            add("desktop, programs off", "idle", **idle(window.pid))
        seeded()
        with Window(hypr) as window:
            add("desktop, programs on", "idle", **idle(window.pid))
            try:
                asked([APP, "service", "status", *js], state("embedded"))
            except Wrong as wrong:
                raise Wrong(f"{wrong}\n{clocked([APP, 'doctor', *js])}") from None
            commands("through the desktop", [APP], "shop · dev", "counter · dev")
            add("desktop, programs on", "after the commands", **idle(window.pid))
            if block == 0:
                window.shot(f"{ref}-serving")
        try:
            for turn in range(REPEATS + 1):
                add("service", "start", turn == 0, **asked([APP, "service", "start", *js]))
                add("service", "status", turn == 0, **asked([APP, "service", "status", *js], state("background")))
                if turn < REPEATS:
                    add("service", "stop", turn == 0, **asked([APP, "service", "stop", *js]))
                    stopped()
            (pid,) = serving()
            add("service", "idle", **idle(pid))
            commands("through the service", [APP], "shop · dev", "counter · dev")
            add("service", "after the commands", **idle(pid))
            with Window(hypr) as window:
                add("service", "with a window beside it", **idle(pid))
                add("desktop, beside a service", "idle", **idle(window.pid))
        finally:
            clocked([APP, "service", "stop", *js])
            stopped()
    end(keyring)


def standalone(ref, block):
    both = {"tabletist-cli": [CLI], "tabletist --standalone": [APP, "--standalone"]}
    local([CLI], "tabletist-cli")
    for name, program in both.items():
        commands(f"{name}, SQLite", [*program, "--profile", "audit"], "shop", "shop")
    direct()
    # Last, as v2026.12.3 and before refuse a DuckDB profile: what they do not
    # run must not come before what is compared. In one, a search looks at the
    # names of tables and not of columns, and the window function is refused
    # to agents.
    if ref == "HEAD":
        for name, program in both.items():
            commands(f"{name}, DuckDB", [*program, "--profile", "duck"], "shop", "shop", duckdb=True)


def guard():
    """Nothing starts unless this is the audit's own namespace."""
    if sys.argv[1] == "standalone":
        fine = os.path.exists("/etc/tabletist/standalone/profiles/audit.toml") and not os.path.exists("/home")
    else:
        fine = os.path.exists(MARKER) and os.environ.get("HOME") == HOME and os.listdir("/home") == ["audit"]
        fine = fine and not os.path.exists("/run/user/1000/bus") and not os.path.exists("/run/user/1000/keyring")
    if not fine or os.getuid() != 1000:
        sys.exit("audit_inside.py runs only inside the namespace audit.py makes")


def main():
    guard()
    kind, ref, block = sys.argv[1], sys.argv[2], int(sys.argv[3])
    if kind == "standalone":
        standalone(ref, block)
    else:
        global m
        import measure as m

        bus = subprocess.Popen(["dbus-daemon", "--config-file=/audit/private-bus.conf", "--nofork", "--nopidfile"])
        while not os.path.exists("/run/user/1000/bus"):
            time.sleep(0.02)
        os.environ["DBUS_SESSION_BUS_ADDRESS"] = "unix:path=/run/user/1000/bus"
        try:
            if kind == "service":
                service(ref, block)
            else:
                desktop(ref, block)
        finally:
            end(bus)
    print(json.dumps({"samples": samples, "facts": facts}))


if __name__ == "__main__":
    main()
