#!/usr/bin/env python3
"""What the window keeps after 100,000-row SQLite results are closed, one
fresh process a session. Diagnostic: AUDIT.md's namespace, data, programs and
quiet checks, and findings in results/2027-01-02-phase-4-8-2-1.

    retention.py quiet
    retention.py run --out DIR --block N [--phase cycles] [--session HEAD+one-arena]...
    retention.py export DIR... > sessions.jsonl
    retention.py report sessions.jsonl|DIR... [--against v0.11.2] [--high 126]

Phases: `cycles` reads memory alone. `arenas` also asks glibc what each arena
holds and which thread worked, through a preloaded helper: no memory or time
result. `timing` times keys and reads memory only after the last close.

`run` is one block. It ends with 75, having kept what it has, when the machine
is not quiet or a session was disturbed: wait with `quiet`, then give the same
command again. A lock shared with builds is held around `run`, not `quiet`.
"""
import argparse
import collections
import contextlib
import json
import os
import re
import shutil
import signal
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET

import audit
import audit_stats

SQL = "select id, label, bucket from big"
PHASES = ("cycles", "arenas", "timing")
ONE_ARENA = "+one-arena"
TIMES = ("first_1000_ms", "all_rows_ms", "load_cpu_ms", "close_ms", "down_ms")
FIFO = "/tmp/arenas"
KEPT = 5 * 1024  # KiB: more free than this in one arena is a result's
LIMIT = 120  # seconds of a session, and 10 more for each load
BUSY = 75  # EX_TEMPFAIL
HARNESSES = re.compile(r"(measure|compare|retention|audit\w*)\.py")


# Inside the namespace.


def arenas_of(text):
    """malloc_info's XML in KiB. What a thread's own cache holds counts as
    used, as glibc counts it."""
    root = ET.fromstring(text)

    def total(of, kind):
        found = of.find(f"total[@type='{kind}']")
        return int(found.get("size")) if found is not None else 0

    used, free, kept = total(root, "mmap"), 0, {}
    for heap in root.findall("heap"):
        idle = total(heap, "fast") + total(heap, "rest")
        used += int(heap.find("system[@type='current']").get("size")) - idle
        free += idle
        if idle > KEPT * 1024:
            kept[heap.get("nr")] = idle // 1024
    return {"used": used // 1024, "free": free // 1024, "kept": kept}


def strip_of(ppm):
    """The tab strip and the footer's right corner of a capture. The start
    page between them lists each closed query, so two pictures of the whole
    window without a tab are never the same."""
    found = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", ppm)
    width, height = int(found[1]), int(found[2])

    def rows(first, last, left):
        return b"".join(ppm[found.end() + 3 * (y * width + left):found.end() + 3 * (y + 1) * width] for y in range(first, last))

    return rows(50, 80, 0) + rows(height - 26, height - 4, width - 130)


def check_runs(path, loads):
    """The app's own history has to hold each load's two runs, whole."""
    with contextlib.closing(sqlite3.connect(f"file:{path}?mode=ro", uri=True)) as history:
        found = history.execute("SELECT rows, result FROM entries WHERE source = 'sql' ORDER BY id").fetchall()
    if found != [(1_000, "ok"), (100_000, "ok")] * loads:
        raise RuntimeError(f"not {loads} whole loads: {len(found)} runs, {found[:4]}")
    return len(found)


class Stray(subprocess.CalledProcessError):
    """What a dispatch would reach is not surely our window. `Launch.close`
    passes over a dispatch that fails, and then ends our own process group."""

    def __init__(self, why):
        super().__init__(1, "dispatch")
        self.why = why

    def __str__(self):
        return self.why


def guarded(ai, m):
    """The audit's compositor, launch and window. Every key and every close is
    a dispatch, whoever sends it, and each goes to the address of the one
    window that `verify` passed, or nowhere."""

    class Hyprland(m.Hyprland):
        launch = None

        def ctl(self, *args):
            if args[0] == "dispatch":
                if self.launch is None:
                    raise Stray("nothing was launched")
                self.launch.allow(args[1])
            return super().ctl(*args)

    class Launch(m.Launch):
        passed_at = None

        def __init__(self, hypr, *rest, **named):
            super().__init__(hypr, *rest, **named)
            hypr.launch = self

        def verify(self):
            """The one window of the app's class is ours, by address, process
            and program, on the measuring output, and is the one captured."""
            self.passed_at = None
            ours = [one for one in self.hypr.json("clients") if re.fullmatch(m.APP_CLASS, one["class"])]
            if len(ours) != 1:
                raise Stray(f"{len(ours)} windows of the app's class, not 1")
            if (ours[0]["address"], ours[0]["pid"]) != (self.address, self.process.pid):
                raise Stray("the window is not the one launched")
            if not os.path.samefile(f"/proc/{self.process.pid}/exe", ai.APP):
                raise Stray("the process is not the program under test")
            if [one["name"] for one in self.hypr.json("monitors") if one["id"] == ours[0]["monitor"]] != [m.OUTPUT]:
                raise Stray("the window is not on the measuring output")
            new = [one["identifier"] for one in m.toplevels(self.hypr.wayland)
                   if one["identifier"] not in self.before and self.matches(one.get("app_id"), one.get("title"))]
            if new != [self.identifier]:
                raise Stray("the captured window is not the one launched")
            self.passed_at = time.monotonic()

        def allow(self, lua):
            if f'"address:{self.address}"' not in lua:
                raise Stray("a dispatch to another window")
            # A check just before a key's clock started serves that one key,
            # so that its cost is not in the key's time.
            if self.passed_at is None or time.monotonic() - self.passed_at > 0.1:
                self.verify()
            self.passed_at = None

    class Window(ai.Window):
        def __init__(self, hypr, env):
            self.hypr, self.launch = hypr, Launch(hypr, [ai.APP], env=env)

        def rest(self):
            picture = super().rest()
            self.launch.verify()
            return picture

    return Hyprland, Window


def free_stage(m, hypr):
    """Stops where another run, or a Tabletist, is on the compositor."""
    width, height = map(int, re.match(r"(\d+)x(\d+)", m.MODE).groups())
    for one in hypr.json("monitors"):
        if one["name"] == m.OUTPUT or abs(one["x"] + 20000) < max(width, one["width"]) and abs(one["y"] + 20000) < max(height, one["height"]):
            raise RuntimeError(f"{one['name']} is where the measuring output goes")
    if any(re.fullmatch(m.APP_CLASS, one["class"]) for one in hypr.json("clients")):
        raise RuntimeError("a Tabletist window is open")
    hypr.eval('assert(tabletist_measure_rule == nil, "another run has its window rule")')


class Session:
    def __init__(self, ai, m, window, phase):
        self.ai, self.m, self.window, self.phase = ai, m, window, phase
        self.said = collections.defaultdict(list)
        self.empty, self.workers = self.look(), {}

    def look(self):
        """The strip once the window holds still."""
        self.window.rest()
        return strip_of(subprocess.run(["grim", "-T", self.window.launch.identifier, "-t", "ppm", "-"],
                                       env=self.window.hypr.env, capture_output=True, check=True, timeout=5).stdout)

    def read(self, threads=True):
        """One reading, in KiB."""
        with open(f"/proc/{self.window.pid}/smaps_rollup") as file:
            of = self.m.parse_smaps_rollup(file.read())
        for name, size in (("pss", of["Pss"]), ("private", of["Private_Clean"] + of["Private_Dirty"]), ("anon", of["Anonymous"])):
            self.said[name].append(size // 1024)
        if threads:
            self.said["threads"].append(int(self.ai.status(self.window.pid, "Threads")))
        if threads and self.phase == "arenas":
            with open(f"{FIFO}.ask", "wb", 0) as ask, open(f"{FIFO}.done", "rb", 0) as done:
                ask.write(b"?")
                if done.read(1) != b".":
                    raise RuntimeError("malloc_info failed")
            with open(f"{FIFO}.xml") as file:
                self.said["arenas"].append(arenas_of(file.read()))

    def ran(self):
        """Nanoseconds each database thread has been on a CPU."""
        found = {}
        for task in os.scandir(f"/proc/{self.window.pid}/task"):
            try:
                with open(f"{task.path}/comm") as name, open(f"{task.path}/schedstat") as spent:
                    if name.read().startswith("tabletist-db"):
                        found[task.name] = int(spent.read().split()[0])
            except OSError:
                pass
        return found

    def load(self):
        """A new tab with the first 1,000 rows, then all 100,000."""
        window, before, cpu = self.window, self.ran(), self.ai.cpu_ms(self.window.pid)
        window.press("CTRL", "t")
        time.sleep(0.5)
        window.type(SQL)
        first = window.timed("CTRL", "Return")
        window.press("", "Escape")
        time.sleep(0.3)
        every = window.timed("", "a")
        if self.look() == self.empty:
            raise RuntimeError("a loaded tab looks like none")
        if self.phase == "timing":
            self.time(first_1000_ms=first, all_rows_ms=every, load_cpu_ms=self.ai.cpu_ms(window.pid) - cpu)
            self.time(down_ms=statistics.median(window.timed("", "Down") for _ in range(3)))
        elif self.phase == "arenas":
            # Numbered as they come: which worker read each result.
            most = max((spent - before.get(tid, 0), tid) for tid, spent in self.ran().items())
            self.said["workers"].append(self.workers.setdefault(most[1], len(self.workers) + 1))

    def time(self, **times):
        for name, value in times.items():
            self.said[name].append(round(value, 2))

    def close(self):
        if self.phase == "timing":
            self.time(close_ms=self.window.timed("CTRL", "w"))
        else:
            self.window.press("CTRL", "w")
        if self.look() != self.empty:
            raise RuntimeError("the tab did not close")

    def run(self, loads):
        """Readings: connected, each load and its close, then 5 and 15 s
        after the last close. `threads` and `arenas` leave the loads out."""
        memory = self.phase != "timing"
        if memory:
            self.read()
        for _ in range(loads):
            self.load()
            if memory:
                self.read(threads=False)
            self.close()
            if memory:
                self.read()
        began = time.monotonic()
        for after in (5, 15):
            time.sleep(max(0, began + after - time.monotonic()))
            self.read()
        runs = check_runs(f"{self.ai.HOME}/.local/state/tabletist/history.sqlite3", loads)
        settled = {name: self.said[name][-2] for name in ("pss", "private", "anon", "threads")}
        return {"loads": loads, "runs": runs, "closes": loads, "settled": settled, **self.said}


def inside(phase, loads, env):
    import audit_inside as ai
    import measure as m

    ai.guard()
    ai.m = m

    def late(*_):
        raise TimeoutError("the session took too long")

    # Ends here first, so that the output and the window rule are taken away.
    signal.signal(signal.SIGALRM, late)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    signal.alarm(LIMIT + 10 * loads)
    with subprocess.Popen(["dbus-daemon", "--config-file=/audit/private-bus.conf", "--nofork", "--nopidfile"]) as bus:
        try:
            until = time.monotonic() + 5
            while not os.path.exists("/run/user/1000/bus"):
                if time.monotonic() > until:
                    raise RuntimeError("private bus missing")
                time.sleep(0.02)
            os.environ["DBUS_SESSION_BUS_ADDRESS"] = "unix:path=/run/user/1000/bus"
            if phase == "arenas":
                os.mkfifo(f"{FIFO}.ask"), os.mkfifo(f"{FIFO}.done")
                env = [*env, "LD_PRELOAD=/app/arenas.so", f"ARENAS={FIFO}"]
            ai.configure("conn:audit1")
            Hyprland, Window = guarded(ai, m)
            hypr = Hyprland()
            free_stage(m, hypr)
            with m.stage(hypr), Window(hypr, env) as window:
                print(json.dumps(Session(ai, m, window, phase).run(loads)))
        finally:
            bus.terminate()


# Outside it.


def lineage(pid):
    """A process and those it came from."""
    found = []
    while pid > 0:
        found.append(pid)
        with open(f"/proc/{pid}/stat") as file:
            pid = int(file.read().rpartition(")")[2].split()[1])
    return found


def other_harness():
    """A Python that runs another measurement, by its script's name: it may
    not know of a lock, and its windows are of our class. Ours that opens no
    window does not count, or two that wait with `quiet` would wait for each
    other."""
    for name in os.listdir("/proc"):
        try:
            if not name.isdigit():
                continue
            with open(f"/proc/{name}/cmdline", "rb") as file:
                words = file.read().decode(errors="replace").split("\0")
            if not os.path.basename(words[0]).startswith("python"):
                continue
            at, script = next(((at, os.path.basename(word)) for at, word in enumerate(words[1:6], 1)
                               if HARNESSES.fullmatch(os.path.basename(word))), (0, None))
            if script == "retention.py" and words[at + 1:at + 2] in (["quiet"], ["report"], ["export"]):
                continue
            if script and os.getpid() not in lineage(int(name)) and int(name) not in lineage(os.getpid()):
                return script
        except OSError:
            pass
    return None


def calm(limit):
    """Whether three quiet seconds in a row came within `limit` seconds."""
    began, quiet = time.monotonic(), 0
    while quiet < 3:
        now = audit.second()
        busy = now["compilers"] or now["cpus_busy"] >= 2.5 or now["memory_pressure"] or audit.tabletist_runs() or other_harness()
        quiet = 0 if busy else quiet + 1
        if quiet < 3 and time.monotonic() - began > limit:
            return False
    return True


def split(session):
    return session.removesuffix(ONE_ARENA), session.endswith(ONE_ARENA)


def one_session(session, block, args, manifest):
    """A fresh process of a fresh tmpfs copy, and what the machine did."""
    ref, one_arena = split(session)
    with tempfile.TemporaryDirectory(prefix="retention-") as folder:
        if subprocess.check_output(["stat", "-f", "-c", "%T", folder], text=True).strip() != "tmpfs":
            sys.exit(f"{folder} is not on tmpfs: set TMPDIR")
        apps, out = os.path.join(folder, "app"), os.path.join(folder, "out")
        os.mkdir(apps), os.mkdir(out)
        program = shutil.copy(os.path.join(audit.ROOT, manifest[ref]["binaries"]["tabletist"]["path"]), os.path.join(apps, "tabletist"))
        digest = audit.sha256(program)
        if digest != manifest[ref]["binaries"]["tabletist"]["sha256"]:
            sys.exit(f"{ref} is not the program its manifest names")
        if args.phase == "arenas":
            subprocess.run(["cc", "-O2", "-Wall", "-Wextra", "-shared", "-fPIC", "-o", os.path.join(apps, "arenas.so"),
                            os.path.join(audit.HERE, "arenas.c")], check=True)
        if not calm(20):
            print("not quiet: a busy machine, an open Tabletist or another measurement", flush=True)
            sys.exit(BUSY)
        base = audit.isolated("desktop", ref, block, apps, out, False)
        command = base[:base.index("/usr/bin/python3")] + [
            "/usr/bin/python3", "-B", "/audit/retention.py", "inside", args.phase, str(args.loads), *(["MALLOC_ARENA_MAX=1"] if one_arena else [])]
        seconds, over = [], threading.Event()

        def watch():
            while not over.is_set():
                seconds.append({**audit.second(), "harness": other_harness()})

        watcher, began = threading.Thread(target=watch), time.monotonic()
        watcher.start()
        try:
            done = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=LIMIT + 10 * args.loads + 60)
        finally:
            over.set()
            watcher.join()
    if done.returncode:
        sys.exit(f"{session}, block {block}, failed:\n{done.stderr[-3000:]}")
    others = sorted({one["harness"] for one in seconds if one["harness"]})
    reason = f"{', '.join(others)} ran" if others else audit_stats.disturbed(seconds)
    return {"phase": args.phase, "session": session, "block": block, "status": "excluded" if reason else "ok", "reason": reason,
            "sha256": digest, "took_s": round(time.monotonic() - began, 1), **json.loads(done.stdout)}


def run(args):
    with open(args.manifest) as file:
        manifest = json.load(file)
    sessions = args.session or ["v0.11.2", "HEAD", "HEAD" + ONE_ARENA]
    if unknown := [one for one in sessions if split(one)[0] not in manifest]:
        sys.exit(f"not in the manifest: {', '.join(unknown)}")
    tools = ("retention.py", "arenas.c", "audit.py", "audit_inside.py", "audit_stats.py", "measure.py", "private-bus.conf")
    audit.begin(args.out, {
        "schema": "tabletist-retention/1", "phase": args.phase, "loads": args.loads, "sessions": sessions,
        "versions": {ref: {"commit": manifest[ref]["commit"], "sha256": manifest[ref]["binaries"]["tabletist"]["sha256"]}
                     for ref in sorted({split(one)[0] for one in sessions})},
        "data": audit.sha256(os.path.join(audit.WORK, "data", "audit.sqlite3")),
        "tools": {name: audit.sha256(os.path.join(audit.HERE, name)) for name in tools}, "host": audit.host()})
    lacking = False
    for place in audit_stats.balanced_order(len(sessions), args.block):
        name = f"{sessions[place]}.{args.block}"
        path = os.path.join(args.out, f"{name}.json")
        if os.path.exists(path):
            continue
        one = one_session(sessions[place], args.block, args, manifest)
        good = one["status"] == "ok"
        audit.keep(path if good else audit.rejected_path(args.out, name, "excluded"), one)
        print(f"{args.phase} {name}: {one['status']} {one['reason'] or ''}".rstrip(), flush=True)
        lacking |= not good
    if lacking:
        sys.exit(BUSY)


def read(paths):
    """The sessions of folders that `run` filled and of exported files."""
    found = []
    for path in paths:
        if os.path.isdir(path):
            for name in sorted(os.listdir(path)):
                if name.endswith(".json") and name != "campaign.json":
                    with open(os.path.join(path, name)) as file:
                        found.append(json.load(file))
        else:
            with open(path) as file:
                found.extend(json.loads(line) for line in file)
    return found


def settled(one, name="pss"):
    """MiB 5 s after the last close."""
    return one["settled"][name] / 1024


def report(found, against, high):
    """Markdown. A session is high by its settled PSS alone; each is shown,
    since a median between two levels says nothing of either."""
    lines = []
    for phase in PHASES:
        good, bad = collections.defaultdict(list), []
        for one in found:
            if one["phase"] == phase:
                good[one["session"]].append(one) if one["status"] == "ok" else bad.append(one)
        if not good and not bad:
            continue
        lines += [f"## {phase}", ""]
        if good:
            lines += ["| Session | High | Settled PSS, MiB, by block | Settled anon, MiB | Threads |", "| --- | ---: | --- | --- | --- |"]
        for session, each in good.items():
            each.sort(key=lambda one: one["block"])
            cells = [" ".join(f"{settled(one, name):.0f}" for one in each) for name in ("pss", "anon")]
            threads = " ".join(str(one["settled"].get("threads", "-")) for one in each)
            lines.append(f"| {session} | {sum(settled(one) > high for one in each)} of {len(each)} | {cells[0]} | {cells[1]} | {threads} |")
        lines += [""] if good else ["No session was accepted.", ""]
        if phase == "arenas" and good:
            lines += ["| Session | Block | Worker of each load | Arenas over 5 MiB free, settled | Used, MiB | Free, MiB |", "| --- | ---: | --- | ---: | ---: | ---: |"]
            for session, each in good.items():
                for one in each:
                    last = one["arenas"][-2]
                    lines.append(f"| {session} | {one['block']} | {' '.join(map(str, one['workers']))} | {len(last['kept'])} | {last['used'] / 1024:.1f} | {last['free'] / 1024:.1f} |")
            lines.append("")
        if phase == "timing" and against in good:
            lines += ["| Time, ms | Session | Median | Minus " + against + " | 95% interval | |", "| --- | --- | ---: | ---: | --- | --- |"]
            for name in TIMES:
                for session, each in good.items():
                    said = audit_stats.compare([one[name] for one in good[against]], [one[name] for one in each], "key_ms")
                    low, top = said["ci95"]
                    lines.append(f"| {name} | {session} | {said['after']:.1f} | {said['difference']:+.1f} | {low:+.1f} to {top:+.1f} | {said['verdict'] if session != against else ''} |")
            lines.append("")
        why = collections.Counter((one["session"], one["reason"], "high" if settled(one) > high else "low") for one in bad)
        lines += [f"Excluded: {session}, {level}, {reason}: {count}." for (session, reason, level), count in sorted(why.items())] + [""] * bool(bad)
    return "\n".join(lines)


def main():
    if sys.argv[1:2] == ["inside"]:
        inside(sys.argv[2], int(sys.argv[3]), sys.argv[4:])
        return
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("quiet").add_argument("--limit", type=float, default=14400, help="seconds to wait at most")
    one = commands.add_parser("run")
    one.add_argument("--out", required=True)
    one.add_argument("--phase", choices=PHASES, default="cycles")
    one.add_argument("--session", action="append", help=f"a version of the manifest, or VERSION{ONE_ARENA}; all three by default")
    one.add_argument("--block", type=int, required=True, help="its number, from 0: the order of its sessions")
    one.add_argument("--loads", type=int, default=15)
    one.add_argument("--manifest", default=os.path.join(audit.BUILDS, "manifest.json"))
    commands.add_parser("export").add_argument("paths", nargs="+")
    one = commands.add_parser("report")
    one.add_argument("paths", nargs="+")
    one.add_argument("--against", default="v0.11.2")
    one.add_argument("--high", type=float, default=126, help="MiB of settled PSS over which a session is high")
    args = parser.parse_args()
    if args.command == "run":
        if args.loads < 1 or args.block < 0:
            parser.error("--loads is at least 1, and --block is not negative")
        run(args)
    elif args.command == "quiet":
        if not calm(args.limit):
            sys.exit("the machine was not quiet in time")
    elif args.command == "export":
        for session in read(args.paths):
            print(json.dumps(session, separators=(",", ":")))
    else:
        print(report(read(args.paths), args.against, args.high))


if __name__ == "__main__":
    main()
