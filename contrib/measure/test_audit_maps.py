import types
import unittest
from pathlib import Path
from unittest.mock import patch

import audit
import audit_maps


class Diagnostics(unittest.TestCase):
    def test_group_by_mapping_and_permission(self):
        rows = audit_maps.read_maps([
            "10-20 r-xp 0 0:1 1 /app/tabletist", "Pss: 32 kB", "Rss: 64 kB",
            "20-30 r--p 0 0:1 1 /app/tabletist", "Pss: 12 kB",
            "30-40 rw-p 0 0:0 0", "Pss: 4 kB",
            "40-50 rw-p 0 0:0 0 [heap]", "Pss: 8 kB",
            "50-60 r-xp 0 0:1 2 /lib/example.so", "Pss: 3 kB",
        ])
        self.assertEqual(rows["app r-xp"], {"Pss": 32, "Rss": 64})
        self.assertEqual(rows["app r--p"]["Pss"], 12)
        self.assertEqual(rows["anonymous"]["Pss"], 12)
        self.assertEqual(rows["other"]["Pss"], 3)

    def test_tmpfs_is_checked_and_copies_are_removed_on_failure(self):
        args = types.SimpleNamespace(tmpfs=True)
        with patch("audit.subprocess.check_output", return_value="ext4"), patch("audit.measure_block") as run:
            with self.assertRaises(SystemExit):
                audit.one_block("desktop", "HEAD", 0, {}, "", args)
            run.assert_not_called()
        with patch("audit.subprocess.check_output", return_value="tmpfs"), patch(
            "audit.measure_block", side_effect=RuntimeError
        ) as run:
            with self.assertRaises(RuntimeError):
                audit.one_block("desktop", "HEAD", 0, {}, "", args)
            self.assertFalse(Path(run.call_args.args[-1]).exists())

    def test_cycles_include_every_close_and_the_settled_reading(self):
        with patch("audit_maps.time.sleep"), patch("builtins.open", unittest.mock.mock_open(
            read_data="10-20 rw-p 0 0:0 0 [heap]\nPss: 44 kB\n"
        )):
            window = unittest.mock.Mock()
            records = audit_maps.repeat_loads(window, 5)
        self.assertEqual([r["phase"] for r in records], ["connected"] + ["loaded", "closed"] * 5 + ["settled"])
        self.assertTrue(all(r["mappings"]["anonymous"]["Pss"] == 44 for r in records))
        self.assertEqual(window.rest.call_count, 5)
