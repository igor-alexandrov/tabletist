import contextlib
import io
import json
import os
import sqlite3
import subprocess
import tempfile
import types
import unittest
from unittest import mock

import audit
import audit_inside
import measure
import retention

XML = """<malloc version="1">
<heap nr="0"><sizes/><total type="fast" count="1" size="1024"/><total type="rest" count="1" size="1024"/><system type="current" size="10240"/></heap>
<heap nr="7"><sizes/><total type="fast" count="0" size="0"/><total type="rest" count="9" size="14680064"/><system type="current" size="15728640"/></heap>
<total type="fast" count="1" size="1"/><total type="rest" count="1" size="1"/><total type="mmap" count="2" size="4096"/>
<system type="current" size="15738880"/></malloc>"""


def session(name, block, pss, status="ok", phase="cycles", **more):
    memory = {"pss": pss * 1024, "private": pss * 1024, "anon": (pss - 50) * 1024, "threads": 57}
    return {"phase": phase, "session": name, "block": block, "status": status, "reason": None if status == "ok" else "a compiler ran",
            "settled": memory, **more}


class Inside(unittest.TestCase):
    def test_arenas_tell_used_from_free_and_which_keep_a_result(self):
        self.assertEqual(retention.arenas_of(XML), {"used": (8192 + 1048576 + 4096) // 1024, "free": 14338, "kept": {"7": 14336}})

    def test_the_helper_answers_from_a_real_process(self):
        with tempfile.TemporaryDirectory() as folder:
            library, base = os.path.join(folder, "arenas.so"), os.path.join(folder, "a")
            subprocess.run(["cc", "-Wall", "-Wextra", "-Werror", "-shared", "-fPIC", "-o", library, os.path.join(audit.HERE, "arenas.c")], check=True)
            os.mkfifo(f"{base}.ask"), os.mkfifo(f"{base}.done")
            with subprocess.Popen(["/usr/bin/cat"], stdin=subprocess.PIPE, env={"LD_PRELOAD": library, "ARENAS": base}) as process:
                with open(f"{base}.ask", "wb", 0) as ask, open(f"{base}.done", "rb", 0) as done:
                    for _ in range(2):
                        ask.write(b"?")
                        self.assertEqual(done.read(1), b".")
                        with open(f"{base}.xml") as file:
                            text = file.read()
                        self.assertIn('<heap nr="0">', text)
                        self.assertEqual(retention.arenas_of(text)["kept"], {})
                process.stdin.close()
                self.assertEqual(process.wait(10), 0)

    def test_the_strip_leaves_out_the_start_pages_list(self):
        def picture(tabs=0, page=0, footer=0):
            rows = [bytes([tabs if 50 <= y < 80 else footer if y >= 174 else page]) * 3 * 200 for y in range(200)]
            return b"P6\n200 200\n255\n" + b"".join(rows)
        self.assertEqual(retention.strip_of(picture()), retention.strip_of(picture(page=9)))
        self.assertNotEqual(retention.strip_of(picture()), retention.strip_of(picture(tabs=9)))
        self.assertNotEqual(retention.strip_of(picture()), retention.strip_of(picture(footer=9)))

    def test_each_load_has_both_runs_whole(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "history")
            with contextlib.closing(sqlite3.connect(path)) as history:
                history.execute("CREATE TABLE entries (id INTEGER PRIMARY KEY, rows, result, source)")
                history.executemany("INSERT INTO entries (rows, result, source) VALUES (?, ?, 'sql')", [(1_000, "ok"), (100_000, "ok")] * 2)
                history.commit()
            self.assertEqual(retention.check_runs(path, 2), 4)
            with self.assertRaises(RuntimeError):
                retention.check_runs(path, 3)



class Guard(unittest.TestCase):
    """The audit's own Window and Launch, with only the compositor's answers
    made up: what of them reaches `hyprctl dispatch`."""

    def setUp(self):
        self.sent = sent = []
        self.clients = [{"address": "0xa", "pid": os.getpid(), "class": "dev.tabletist.Tabletist", "monitor": 7},
                        {"address": "0xb", "pid": 2, "class": "foot", "monitor": 0}]
        self.monitors = [{"id": 0, "name": "DP-1", "x": 0, "y": 0, "width": 2560, "height": 1440}, {"id": 7, "name": measure.OUTPUT}]
        self.toplevels = [{"identifier": "new", "app_id": "dev.tabletist.Tabletist", "title": "t"}]

        def ctl(_, *args):
            if args[0] == "dispatch":
                sent.append(args[1])
            return json.dumps({"clients": self.clients, "monitors": self.monitors}.get(args[0]))

        for target, name, value in ((measure.Hyprland, "__init__", lambda _: None), (measure.Hyprland, "ctl", ctl),
                                    (measure, "toplevels", lambda _: self.toplevels), (audit_inside, "APP", "/proc/self/exe"),
                                    (audit_inside, "m", measure), (measure.Launch, "__init__", lambda *_, **__: None),
                                    (measure.os, "killpg", lambda *_: None)):
            patched = mock.patch.object(target, name, value, create=True)
            patched.start()
            self.addCleanup(patched.stop)
        Hyprland, Window = retention.guarded(audit_inside, measure)
        self.hypr = Hyprland()
        self.hypr.wayland = "w"
        self.window = Window(self.hypr, [])
        launch = self.launch = self.window.launch
        launch.hypr = self.hypr
        launch.address, launch.identifier, launch.before = "0xa", "new", set()
        launch.app_class, launch.title, launch.profiles, launch.profile = measure.APP_CLASS, ".*", set(), None
        launch.process, launch.log = types.SimpleNamespace(pid=os.getpid(), wait=lambda _: 0), io.BytesIO()

    def ways(self):
        def timed():
            with mock.patch.object(audit_inside.Window, "rest", return_value="p"):
                self.window.timed("", "a")
        return (lambda: self.window.press("", "a"), lambda: self.window.type("a"), lambda: self.launch.send("", "a"), timed)

    def strays(self):
        yield "clients", [*self.clients, {**self.clients[0], "address": "0xc"}]
        yield "clients", self.clients[1:]
        yield "clients", [{**self.clients[0], "pid": 1}]
        yield "clients", [{**self.clients[0], "address": "0xc"}]
        yield "clients", [{**self.clients[0], "monitor": 0}]
        yield "toplevels", [*self.toplevels, {**self.toplevels[0], "identifier": "another"}]

    def test_keys_and_the_close_reach_our_window(self):
        for way in self.ways()[:3]:
            way()
        self.launch.close()
        self.assertEqual(len(self.sent), 4)
        self.assertTrue(all('"address:0xa"' in lua for lua in self.sent))

    def test_no_way_of_sending_passes_a_window_that_is_not_surely_ours(self):
        for name, value in list(self.strays()):
            with mock.patch.object(self, name, value):
                for way in self.ways():
                    with self.assertRaises(retention.Stray):
                        way()
                self.launch.close()
        self.assertEqual(self.sent, [])

    def test_another_program_gets_nothing(self):
        with mock.patch.object(audit_inside, "APP", "/usr/bin/env"):
            for way in self.ways():
                with self.assertRaises(retention.Stray):
                    way()
            self.launch.close()
        self.assertEqual(self.sent, [])

    def test_a_dispatch_to_another_address_or_before_a_launch_is_refused(self):
        with self.assertRaises(retention.Stray):
            self.hypr.ctl("dispatch", 'hl.dsp.window.close({ window = "address:0xb" })')
        self.hypr.launch = None
        with self.assertRaises(retention.Stray):
            self.launch.send("", "a")
        self.assertEqual(self.sent, [])

    def test_one_check_serves_one_key(self):
        self.launch.verify()
        with mock.patch.object(self.launch, "verify", side_effect=retention.Stray("again")):
            self.launch.send("", "a")
            with self.assertRaises(retention.Stray):
                self.launch.send("", "a")

    def test_a_taken_stage_is_refused(self):
        with mock.patch.object(measure.Hyprland, "eval", create=True) as rule:
            for name, value in (("monitors", self.monitors), ("monitors", [{**self.monitors[0], "x": -20100, "y": -20100}]), ("clients", self.clients)):
                free = {"monitors": self.monitors[:1], "clients": self.clients[1:], name: value}
                with mock.patch.multiple(self, **free), self.assertRaises(RuntimeError):
                    retention.free_stage(measure, self.hypr)
            rule.assert_not_called()
            with mock.patch.multiple(self, monitors=self.monitors[:1], clients=self.clients[1:]):
                retention.free_stage(measure, self.hypr)
            rule.assert_called_once()


class Quiet(unittest.TestCase):
    def test_another_measurement_is_seen_and_what_is_ours_or_only_waits_is_not(self):
        with tempfile.TemporaryDirectory() as folder:
            script = os.path.join(folder, "compare.py")
            with open(script, "w") as file:
                file.write("print(flush=True); input()")
            with subprocess.Popen(["python3", script], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
                process.stdout.readline()
                self.assertNotEqual(retention.other_harness(), "compare.py")
                with mock.patch.object(retention, "lineage", return_value=[]):
                    self.assertIsNotNone(retention.other_harness())
                process.communicate(b"\n")
            with subprocess.Popen(["cat", "-", script], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as process:
                with mock.patch.object(retention, "lineage", return_value=[]), mock.patch.object(os, "listdir", return_value=[str(process.pid)]):
                    self.assertIsNone(retention.other_harness())
                process.communicate(b"")

    def test_two_that_wait_do_not_wait_for_each_other_and_a_run_still_counts(self):
        with tempfile.TemporaryDirectory() as folder:
            script = os.path.join(folder, "retention.py")
            with open(script, "w") as file:
                file.write("print(flush=True); input()")
            for words, seen in ((["quiet", "--limit", "9"], None), (["report", "run"], None), (["export", "run"], None),
                                (["run", "--out", "quiet"], "retention.py"), (["inside", "cycles", "15"], "retention.py"), ([], "retention.py")):
                with self.subTest(words), subprocess.Popen(["python3", "-B", script, *words], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
                    process.stdout.readline()
                    with mock.patch.object(retention, "lineage", return_value=[]), mock.patch.object(os, "listdir", return_value=[str(process.pid)]):
                        found = retention.other_harness()
                    process.communicate(b"\n")
                    self.assertEqual(found, seen)

    def test_an_open_window_or_another_measurement_is_not_quiet(self):
        still = {"compilers": 0, "cpus_busy": 0.1, "memory_pressure": 0}
        for harness, window, quiet in ((None, None, True), ("compare.py", None, False), (None, "12", False)):
            with mock.patch.object(audit, "second", return_value=still), mock.patch.object(retention, "other_harness", return_value=harness), \
                    mock.patch.object(audit, "tabletist_runs", return_value=window):
                self.assertEqual(retention.calm(0.01) if not quiet else retention.calm(5), quiet)


class Campaign(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.out = os.path.join(folder.name, "out")
        self.manifest = os.path.join(folder.name, "manifest.json")
        with open(self.manifest, "w") as file:
            json.dump({ref: {"commit": "c", "binaries": {"tabletist": {"sha256": ref, "path": ref}}} for ref in ("v0.11.2", "HEAD")}, file)
        for name, value in (("sha256", "s"), ("host", {})):
            patched = mock.patch.object(audit, name, return_value=value)
            patched.start()
            self.addCleanup(patched.stop)

    def run_with(self, results, **changed):
        args = types.SimpleNamespace(**{**dict(out=self.out, phase="cycles", loads=15, session=None, block=0, manifest=self.manifest), **changed})
        with mock.patch.object(retention, "one_session", side_effect=results) as one, contextlib.redirect_stdout(io.StringIO()):
            retention.run(args)
        return [call.args[:2] for call in one.call_args_list]

    def test_what_was_excluded_is_kept_and_run_again_and_a_whole_block_is_not(self):
        with self.assertRaises(SystemExit) as busy:
            self.run_with([session("v0.11.2", 0, 99, "excluded"), session("HEAD", 0, 102), session("HEAD", 0, 100)])
        self.assertEqual(busy.exception.code, retention.BUSY)
        self.assertEqual(self.run_with([session("v0.11.2", 0, 99)]), [("v0.11.2", 0)])
        self.assertEqual(len(retention.read([self.out])), 4)
        self.assertEqual(self.run_with([]), [])

    def test_another_campaign_does_not_go_on_in_the_folder(self):
        self.run_with([session("HEAD", 0, 100)], session=["HEAD"])
        with self.assertRaises(SystemExit):
            self.run_with([], session=["HEAD"], loads=5)
        with self.assertRaises(SystemExit):
            self.run_with([], session=["candidate"])


class Report(unittest.TestCase):
    def test_each_session_is_shown_and_excluded_ones_are_named_by_level(self):
        text = retention.report([session("HEAD", 1, 154), session("HEAD", 0, 102), session("HEAD", 1, 153, "excluded")], "v0.11.2", 126)
        self.assertIn("| HEAD | 1 of 2 | 102 154 | 52 104 | 57 57 |", text)
        self.assertIn("Excluded: HEAD, high, a compiler ran: 1.", text)

    def test_a_phase_with_nothing_accepted_still_says_what_was_excluded(self):
        for phase in retention.PHASES:
            text = retention.report([session("HEAD", 0, 153, "excluded", phase)], "v0.11.2", 126)
            self.assertEqual(text, f"## {phase}\n\nNo session was accepted.\n\nExcluded: HEAD, high, a compiler ran: 1.\n")
        self.assertEqual(retention.report([], "v0.11.2", 126), "")

    def test_times_are_held_to_the_audits_thresholds(self):
        times = {name: [48.0] * 15 for name in retention.TIMES}
        slow = {**times, "close_ms": [148.0] * 15}
        text = retention.report([session("v0.11.2", 0, 99, phase="timing", **times), session("HEAD", 0, 102, phase="timing", **slow)], "v0.11.2", 126)
        self.assertRegex(text, r"close_ms \| HEAD \| 148\.0 \| \+100\.0 .*regression")
        self.assertRegex(text, r"all_rows_ms \| HEAD \| 48\.0 \| \+0\.0 .*within")

    def test_what_is_exported_reads_back(self):
        with tempfile.TemporaryDirectory() as folder:
            one = session("HEAD", 0, 102)
            with open(os.path.join(folder, "HEAD.0.json"), "w") as file:
                json.dump(one, file)
            said = io.StringIO()
            with contextlib.redirect_stdout(said), mock.patch("sys.argv", ["retention.py", "export", folder]):
                retention.main()
            path = os.path.join(folder, "sessions.jsonl")
            with open(path, "w") as file:
                file.write(said.getvalue())
            self.assertEqual(retention.read([path]), [one])


if __name__ == "__main__":
    unittest.main()
