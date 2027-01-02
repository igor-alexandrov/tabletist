"""Diagnostic only. Compare a warm executable with fresh disk and tmpfs copies."""
import argparse
import collections
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

import audit


def group(header):
    fields = header.split()
    if fields[-1] == "/app/tabletist":
        return "app " + fields[1]
    if len(fields) < 6 or fields[5].startswith("["):
        return "anonymous"
    return "other"


def read_maps(lines):
    sums = collections.defaultdict(collections.Counter)
    for line in lines:
        if re.match(r"^[a-f0-9]+-", line):
            key = group(line)
        elif line.split(":")[0] in ("Pss", "Rss", "Anonymous", "Private_Dirty", "Private_Clean",
                                    "FilePmdMapped", "AnonHugePages"):
            sums[key][line.split(":")[0]] += int(line.split()[1])
    return sums


def inside():
    import audit_inside
    import measure

    audit_inside.guard()
    with subprocess.Popen(["dbus-daemon", "--config-file=/audit/private-bus.conf", "--nofork", "--nopidfile"]) as bus:
        try:
            for _ in range(100):
                if os.path.exists("/run/user/1000/bus"):
                    break
                time.sleep(0.02)
            else:
                raise RuntimeError("private bus missing")
            os.environ["DBUS_SESSION_BUS_ADDRESS"] = "unix:path=/run/user/1000/bus"
            observe(audit_inside, measure)
        finally:
            bus.terminate()


def observe(audit_inside, measure):
    audit_inside.m = measure
    hypr = measure.Hyprland()
    cycles = "--cycles" in sys.argv
    if cycles:
        audit_inside.configure("conn:audit1")
    with measure.stage(hypr), audit_inside.Window(hypr) as window:
        if cycles:
            print(json.dumps(repeat_loads(window, int(sys.argv[3]))))
            return
        time.sleep(1)
        with open(f"/proc/{window.pid}/smaps") as maps:
            print(json.dumps(read_maps(maps)))


def repeat_loads(window, loads):
    """Separate diagnostic with identical SQL tabs opened one at a time."""
    records = []

    def sample(phase):
        with open(f"/proc/{window.pid}/smaps") as maps:
            records.append({"phase": phase, "mappings": read_maps(maps)})

    sample("connected")
    for _ in range(loads):
        window.press("CTRL", "t")
        time.sleep(0.5)
        window.type("select id, label, bucket from big")
        window.timed("CTRL", "Return")
        window.press("", "Escape")
        time.sleep(0.3)
        window.timed("", "a")
        sample("loaded")
        window.press("CTRL", "w")
        window.rest()
        sample("closed")
    time.sleep(5)
    sample("settled")
    return records


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cycles", action="store_true", help="repeat loading and closing 100,000 rows")
    parser.add_argument("--loads", type=int, default=5, choices=(5, 15))
    parser.add_argument("--one-arena", action="store_true", help="diagnostic only, limit the child to one glibc arena")
    args = parser.parse_args()
    if args.one_arena and not args.cycles:
        parser.error("--one-arena requires --cycles")
    if not args.cycles and args.loads != 5:
        parser.error("--loads requires --cycles")
    refs = audit.REFS
    placements = (("original", None), ("copy", audit.WORK), ("tmpfs", "/tmp"))
    if args.cycles:
        refs, placements = [refs[0], refs[-1]], placements[-1:]
        if args.one_arena:
            refs = ["HEAD"]
    with open(Path(audit.BUILDS) / "manifest.json") as file:
        manifest = json.load(file)
    for block in range(3):
        for ref in (refs if block % 2 == 0 else refs[::-1]):
            folder = audit.programs(ref, manifest)
            for label, parent in placements:
                with tempfile.TemporaryDirectory(dir=parent) as out:
                    apps = folder
                    if parent:
                        apps = out
                        shutil.copy(Path(folder) / "tabletist", out)
                    digest = audit.sha256(Path(apps) / "tabletist")
                    if digest != manifest[ref]["binaries"]["tabletist"]["sha256"]:
                        raise ValueError("executable changed")
                    audit.wait_quiet(300)
                    if audit.tabletist_runs():
                        sys.exit("another Tabletist is running")
                    base = audit.isolated("desktop", ref, 0, apps, out, False)
                    if args.one_arena:
                        index = base.index("/usr/bin/python3")
                        base[index:index] = ["--setenv", "MALLOC_ARENA_MAX", "1"]
                        label = "tmpfs, MALLOC_ARENA_MAX=1"
                    command = base[:base.index("/usr/bin/python3")] + [
                        "python3", "-B", "/audit/audit_maps.py", "desktop"]
                    if args.cycles:
                        command.extend(["--cycles", str(args.loads)])
                    maps = json.loads(subprocess.check_output(command, timeout=240))
                    print(json.dumps(dict(ref=ref, sha256=digest, block=block, placement=label,
                                          KiB=maps)), flush=True)


if __name__ == "__main__":
    if sys.argv[1:2] == ["desktop"]:
        inside()
    else:
        main()
