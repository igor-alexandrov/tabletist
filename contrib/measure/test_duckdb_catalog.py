import json
import os
import sys
import types
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import duckdb_catalog as catalog


class Catalog(unittest.TestCase):
    def test_each_way_is_in_each_place_equally_often(self):
        turns = [catalog.turned(turn) for turn in range(40)]
        for place in range(5):
            for way in catalog.WAYS:
                self.assertEqual(sum(turn[place] == way for turn in turns), 8)

    def test_a_ways_time_is_its_steps_and_is_held_to_the_present_one(self):
        rows = [
            {"fixture": fixture, "way": way, "steps": [["relations", at + 1], ["columns", 2 if way == "present" else 1]]}
            for fixture in catalog.FIXTURES for way in catalog.WAYS for at in range(3)
        ]
        lines = catalog.summary(rows)
        self.assertEqual(len(lines), 10)
        self.assertEqual((lines[0]["total_ms"], lines[0]["difference_ms"], lines[0]["n"]), (4, 0, 3))
        self.assertEqual((lines[1]["difference_ms"], lines[1]["steps_ms"]), (-1, {"relations": 2, "columns": 1}))

    def test_a_check_tells_no_words_of_the_engine(self):
        failed = types.SimpleNamespace(returncode=134, stdout="", stderr="/a/path words")
        self.assertEqual(catalog.told(failed), {"fails": True})
        said = {"same_columns": True, "every_relation_has_a_column_row": True, "keys": 1, "tables_excluded_now": [["a", "b"]], "marked": [["a", "c"]]}
        one = catalog.told(types.SimpleNamespace(returncode=0, stdout=json.dumps(said)))
        self.assertEqual((one["generated_not_marked"], one["marked_as_maybe_generated"]), (1, 1))


if __name__ == "__main__":
    unittest.main()
