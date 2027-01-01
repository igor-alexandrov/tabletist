"""Tests of the audit's arithmetic, its checks of answers and its campaigns:
python3 -m unittest discover contrib/measure. None starts a program."""

import json
import os
import sqlite3
import tempfile
import types
import unittest
from unittest import mock

import audit
import audit_inside
import audit_stats


class Order(unittest.TestCase):
    def test_every_version_follows_every_other_equally_often(self):
        follows = {}
        for block in range(4):
            order = audit_stats.balanced_order(4, block)
            self.assertEqual(sorted(order), [0, 1, 2, 3])
            for pair in zip(order, order[1:]):
                follows[pair] = follows.get(pair, 0) + 1
        self.assertEqual(len(follows), 12)
        self.assertEqual(set(follows.values()), {1})

    def test_any_count_has_each_version_once(self):
        for count in (1, 2, 3):
            for block in range(6):
                self.assertEqual(sorted(audit_stats.balanced_order(count, block)), list(range(count)))


class Figures(unittest.TestCase):
    def test_a_tail_needs_a_hundred_samples(self):
        self.assertNotIn("p95", audit_stats.describe(range(99)))
        self.assertEqual(audit_stats.describe(range(101))["p95"], 95)

    def test_the_spread_is_not_moved_by_one_outlier(self):
        self.assertEqual(audit_stats.describe([1, 2, 3, 4, 900])["mad"], 1)

    def test_a_change_needs_both_its_share_and_its_amount(self):
        # 20% of 2 ms is under half a millisecond; 2% of 200 is under a tenth.
        self.assertEqual(audit_stats.verdict(2.0, 0.39, 0.41, "cli_ms"), "below threshold, interval excludes zero")
        self.assertEqual(audit_stats.verdict(200.0, 3.9, 4.1, "cli_ms"), "below threshold, interval excludes zero")
        self.assertEqual(audit_stats.verdict(2.0, 0.6, 0.8, "cli_ms"), "regression")
        self.assertEqual(audit_stats.verdict(2.0, -0.8, -0.6, "cli_ms"), "improvement")

    def test_a_wide_interval_is_never_within_the_threshold(self):
        self.assertEqual(audit_stats.verdict(2.0, -0.1, 0.9, "cli_ms"), "inconclusive")
        self.assertEqual(audit_stats.verdict(2.0, -0.1, 0.1, "cli_ms"), "within threshold")

    def test_more_throughput_is_better(self):
        self.assertEqual(audit_stats.verdict(100.0, 20, 30, "per_second"), "improvement")
        self.assertEqual(audit_stats.verdict(100.0, -30, -20, "per_second"), "regression")

    def test_blocks_that_differ_widen_the_interval(self):
        # The same samples; in the second, each block has its own level.
        even = [[1, 2, 3, 4]] * 4
        uneven = [[1] * 4, [2] * 4, [3] * 4, [4] * 4]
        width = lambda said: said["ci95"][1] - said["ci95"][0]
        self.assertGreater(
            width(audit_stats.compare(uneven, uneven, "cli_ms")), width(audit_stats.compare(even, even, "cli_ms"))
        )


class Disturbed(unittest.TestCase):
    def second(self, **of):
        return {"compilers": 0, "cpus_busy": 1.5, "memory_pressure": 0.0, "swapped_in": 7, **of}

    def test_what_spoils_a_block(self):
        calm = [self.second()] * 20
        self.assertIsNone(audit_stats.disturbed(calm))
        self.assertIsNone(audit_stats.disturbed(calm + [self.second(cpus_busy=6.0)] * 20))
        self.assertIsNone(audit_stats.disturbed(calm + [self.second(cpus_busy=6.1)]))
        for spoiled in (
            [], calm + [self.second(compilers=1)], calm + [self.second(cpus_busy=6.1)] * 3,
            calm + [self.second(memory_pressure=0.1)], calm + [self.second(swapped_in=8)],
        ):
            self.assertIsNotNone(audit_stats.disturbed(spoiled))


class Answers(unittest.TestCase):
    def test_json_and_csv_of_the_same_rows(self):
        columns, rows = ["id", "note"], [(1, None), (20000000001, "a,b")]
        js = json.dumps({"columns": [{"name": "id"}, {"name": "note"}], "rows": [list(row) for row in rows], "truncated": False})
        text = 'id,note\n1,\n20000000001,"a,b"\n'
        for form, said in (("json", js), ("csv", text)):
            self.assertEqual(
                audit_inside.digest(*audit_inside.answer(said, form), form), audit_inside.digest(columns, rows, form)
            )

    def test_nothing_is_rounded_and_nothing_passes_for_another(self):
        right = audit_inside.digest(["n"], [[123456789012]])
        for columns, rows in (
            (["n"], [[123456789013]]), (["m"], [[123456789012]]), (["n"], [["123456789012 "]]), (["n"], [[None]]),
            (["n"], []),
        ):
            self.assertNotEqual(audit_inside.digest(columns, rows), right)
        self.assertNotEqual(audit_inside.digest(["n"], [[None]]), audit_inside.digest(["n"], [["None"]]))
        self.assertNotEqual(audit_inside.digest(["n"], [[None]]), audit_inside.digest(["n"], [[""]]))
        with self.assertRaises(audit_inside.Wrong):
            audit_inside.digest(["n"], [[1.5]])

    def test_an_answer_cut_short_is_wrong(self):
        with self.assertRaises(audit_inside.Wrong):
            audit_inside.answer('{"columns": [], "rows": [], "truncated": true}', "json")


CAMPAIGN = {
    "quick": False, "blocks": 2, "plan": {"service": ["HEAD"]},
    "versions": {"HEAD": {"commit": "c", "binaries": {"tabletist": "h"}}},
}


class Campaigns(unittest.TestCase):
    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        self.folder = os.path.join(made.name, "run")
        self.mark = audit.begin(self.folder, CAMPAIGN)

    def block(self, number, name=None, **of):
        one = {
            "campaign": self.mark, "kind": "service", "ref": "HEAD", "block": number, "quick": False, "status": "ok",
            "reason": None, "commit": "c", "binaries": {"tabletist": "h"}, "samples": [], "facts": {}, **of,
        }
        audit.keep(os.path.join(self.folder, name or f"service-HEAD-{number}.json"), one)

    def refused(self, words):
        with self.assertRaises(SystemExit) as said:
            audit.load(self.folder)
        self.assertIn(words, str(said.exception))

    def test_a_whole_campaign_loads_with_its_rejected_attempts(self):
        self.block(0)
        self.block(1)
        self.block(1, "service-HEAD-1.disturbed1.json", status="disturbed")
        _, blocks, rejected = audit.load(self.folder)
        self.assertEqual((len(blocks), len(rejected)), (2, 1))

    def test_what_a_report_refuses(self):
        for words, of in (
            ("not what its name says", {"status": "disturbed"}), ("a pilot's block", {"quick": True}),
            ("another campaign", {"campaign": "x"}), ("other programs", {"binaries": {"tabletist": "other"}}),
            ("other programs", {"binaries": {}}), ("other programs", {"commit": "d"}), ("not what its name says", {"block": 0}),
        ):
            with self.subTest(words=words, of=of):
                self.setUp()
                self.block(0)
                self.block(1, "service-HEAD-1.json", **of)
                self.refused(words)

    def test_a_campaign_with_a_block_lacking_or_too_many(self):
        self.block(0)
        self.refused("not complete")
        self.block(1)
        self.block(2)
        self.refused("not complete")

    def test_a_second_copy_of_a_block_is_refused(self):
        self.block(0)
        self.block(1)
        self.block(1, "service-HEAD-1.copy.json")
        self.refused("not what its name says")

    def test_a_pilot_has_no_result(self):
        folder = self.folder + "-pilot"
        audit.begin(folder, {**CAMPAIGN, "quick": True})
        with self.assertRaises(SystemExit):
            audit.load(folder)

    def test_going_on_takes_the_very_same_campaign(self):
        self.assertEqual(audit.begin(self.folder, dict(CAMPAIGN)), self.mark)
        with open(os.path.join(self.folder, "campaign.json")) as file:
            before = file.read()
        for of in ({"blocks": 3}, {"quick": True}, {"data": {"a": "b"}}, {"versions": {}}):
            with self.assertRaises(SystemExit):
                audit.begin(self.folder, {**CAMPAIGN, **of})
        with open(os.path.join(self.folder, "campaign.json")) as file:
            self.assertEqual(file.read(), before)

    def test_nothing_is_written_over(self):
        self.block(0)
        with self.assertRaises(FileExistsError):
            self.block(0)
        first = audit.rejected_path(self.folder, "service-HEAD-1", "disturbed")
        audit.keep(first, {})
        self.assertNotEqual(audit.rejected_path(self.folder, "service-HEAD-1", "disturbed"), first)

    def test_nothing_to_run_and_programs_that_are_not_there(self):
        whole = {"commit": "c", "binaries": {"tabletist": {"sha256": "h"}, "tabletist-cli": {"sha256": "i"}}}
        part = {"commit": "c", "binaries": {"tabletist": {"sha256": "h"}}}
        for words, manifest, of in (
            ("nothing to run", {"v0.11.2": part}, {"ref": ["v0.11.2"], "kind": ["service"]}),
            ("nothing to run", {"HEAD": whole}, {"ref": ["HEAD"], "blocks": 0}),
            ("not in the manifest", {}, {"ref": ["HEAD"]}), ("not in the manifest", {"HEAD": whole}, {}),
            ("no tabletist-cli", {"HEAD": part}, {"ref": ["HEAD"]}),
        ):
            args = types.SimpleNamespace(**{"ref": None, "kind": None, "blocks": 4, "quick": False, **of})
            with self.subTest(words=words), self.assertRaises(SystemExit) as said:
                audit.campaign_of(args, manifest)
            self.assertIn(words, str(said.exception))


class Data(unittest.TestCase):
    """With fewer rows: the rules are the same."""

    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        self.folder = made.name
        fewer = {name: (min(count, 5000), columns, values) for name, (count, columns, values) in audit.TABLES.items()}
        patch = mock.patch.object(audit, "TABLES", fewer)
        patch.start()
        self.addCleanup(patch.stop)

    def made(self, name):
        folder = os.path.join(self.folder, name)
        audit.make_data(folder)
        return folder

    def test_the_rows_are_what_the_arithmetic_says(self):
        connection = sqlite3.connect(os.path.join(self.made("a"), "audit.sqlite3"))
        self.addCleanup(connection.close)
        one = lambda sql: connection.execute(sql).fetchone()
        for name, (count, _, _) in audit.TABLES.items():
            self.assertEqual(one(f"SELECT count(*), min(id), max(id) FROM {name}"), (count, 1, count))
        self.assertEqual(one("SELECT name, city FROM customers WHERE id = 4242"), ("Customer 4242", "City 42"))
        self.assertEqual(one("SELECT customer_id, status, total_cents FROM orders WHERE id = 5"), (9596, "paid", 285))
        self.assertEqual(len(one("SELECT * FROM wide")), 50)
        self.assertEqual(one("SELECT count(*) - count(note), count(body) FROM texts"), (3334, 5000))
        self.assertEqual(
            connection.execute("SELECT note FROM texts WHERE id <= 3 ORDER BY id").fetchall(), [(None,), (None,), ("noted",)]
        )

    def test_made_again_it_expects_the_same(self):
        said = []
        for name in ("a", "b"):
            with open(os.path.join(self.made(name), "expected.json")) as file:
                said.append(json.load(file))
        self.assertEqual(*said)
        self.assertEqual(set(said[0]), set(audit_inside.QUERIES))
        self.assertEqual(said[0]["50 long texts"]["json"][0], 50)
        self.assertNotEqual(said[0]["50 long texts"]["json"], said[0]["50 long texts"]["csv"])

    def test_both_engines_get_the_same_values(self):
        # Only the counter that numbers the rows is each engine's own.
        for lite, duck, (_, _, values) in zip(audit.script("sqlite"), audit.script("duckdb"), audit.TABLES.values()):
            self.assertEqual(lite.split(" FROM (")[0], duck.split(" FROM (")[0])
            self.assertIn(values, lite)


class Report(unittest.TestCase):
    def test_wakeups_and_a_live_process_peak_are_left_out(self):
        window = {"rss": 5, "peak_rss": 6, "pss": 4, "wakeups_per_s": -84.4, "idle_cpu_percent": 0.0}
        command = {"wall_ms": 3.0, "peak_rss": 7, "first_byte_ms": None}
        block = {"kind": "service", "ref": "HEAD", "block": 0, "samples": [
            {"scenario": name, "operation": "one", "warmup": False, "metrics": metrics}
            for name, metrics in (("window", window), ("command", command))
        ]}
        lines = {(line["scenario"], line["metric"]): line["versions"]["HEAD"]["median"] for line in audit.summarize([block])}
        self.assertEqual(lines, {
            ("window", "rss"): 5, ("window", "pss"): 4, ("window", "idle_cpu_percent"): 0.0,
            ("command", "wall_ms"): 3.0, ("command", "peak_rss"): 7,
        })
        # The block itself keeps them.
        self.assertEqual((window["peak_rss"], window["wakeups_per_s"]), (6, -84.4))

    def test_what_it_writes(self):
        with tempfile.TemporaryDirectory() as made:
            folder = os.path.join(made, "run")
            version = lambda name: {"commit": name, "binaries": {"tabletist": name}}
            mark = audit.begin(folder, {
                "quick": False, "blocks": 2, "plan": {"desktop": ["v0.11.2", "HEAD"]},
                "versions": {"v0.11.2": version("old"), "HEAD": version("new")},
            })
            sample = lambda warmup, ms, pss: {
                "scenario": "start, fresh", "operation": "launch", "warmup": warmup, "metrics": {"settled_ms": ms, "pss": pss},
            }
            mib = audit_stats.MIB
            for ref, name, ms, pss in (("v0.11.2", "old", 100.0, 80 * mib), ("HEAD", "new", 130.0, 80 * mib)):
                for block in range(2):
                    audit.keep(os.path.join(folder, f"desktop-{ref}-{block}.json"), {
                        "campaign": mark, "kind": "desktop", "ref": ref, "block": block, "quick": False, "status": "ok",
                        "reason": None, "commit": name, "binaries": {"tabletist": name}, "facts": {},
                        "samples": [sample(True, 9999.0, 1)] + [sample(False, ms, pss)] * 3,
                    })
            audit.report(types.SimpleNamespace(folder=folder, to=None, pilot=False))
            with open(os.path.join(folder, "summary.json")) as file:
                lines = {line["metric"]: line for line in json.load(file)["lines"]}
            with open(os.path.join(folder, "summary.md")) as file:
                text = file.read()
        settled = lines["settled_ms"]
        self.assertEqual((settled["versions"]["HEAD"]["n"], settled["versions"]["HEAD"]["max"]), (6, 130.0))
        (one,) = settled["comparisons"]
        self.assertEqual((one["from"], one["to"], one["difference"], one["verdict"]), ("v0.11.2", "HEAD", 30.0, "regression"))
        self.assertAlmostEqual(one["relative"], 0.3)
        self.assertEqual(lines["pss"]["comparisons"][0]["verdict"], "within threshold")
        self.assertIn("| launch | settled_ms | 6/6 | 100.0 ms ± 0.00 ms | 130.0 ms ± 0.00 ms | v0.11.2: +30.0 ms (+30.0%) | regression |", text)
        self.assertIn("80.0 MiB", text)
        self.assertNotIn("PILOT", text)


class Locks(unittest.TestCase):
    def test_a_lock_files_packages(self):
        text = '[[package]]\nname = "a"\nversion = "1.0.0"\nsource = "x"\n\n[[package]]\nname = "b"\nversion = "2.0.0"\n'
        self.assertEqual(audit.packages(text), {("a", "1.0.0", "x"), ("b", "2.0.0", "")})


if __name__ == "__main__":
    unittest.main()
