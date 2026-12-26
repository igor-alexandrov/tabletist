"""Check the Windows relay build's native dependency handoff."""

import tomllib
import unittest

from duckdb_config import config


class DuckDBConfig(unittest.TestCase):
    target = "x86_64-pc-windows-msvc"
    out = r"D:\runner work\target\debug\build\libduckdb-sys-abc\out"
    build = {
        "reason": "build-script-executed",
        "package_id": "registry+https://example.org/index#libduckdb-sys@1.20000.1",
        "out_dir": out,
        "linked_paths": ["native=" + out],
        "linked_libs": [
            "static:+whole-archive=duckdb_static_extension_autoregister",
            "static=duckdb", "dylib=ws2_32", "dylib=rstrtmgr", "dylib=bcrypt",
        ],
    }

    def test_preserves_bindings_and_link_order_for_the_host_only(self):
        messages = [
            dict(self.build, reason="compiler-artifact"),
            dict(self.build, package_id="registry+https://example.org/index#other@1"),
            self.build,
            {"reason": "build-finished", "success": True},
        ]
        parsed = tomllib.loads(config(messages, self.target))
        self.assertEqual(list(parsed["target"]), [self.target])
        override = parsed["target"][self.target]["duckdb"]
        self.assertEqual(override["rustc-env"]["OUT_DIR"], self.out)
        self.assertEqual(override["rustc-link-search"], self.build["linked_paths"])
        self.assertEqual(override["rustc-link-lib"], self.build["linked_libs"])

    def test_missing_or_ambiguous_output_fails(self):
        for builds in ([], [self.build, self.build]):
            with self.assertRaises(SystemExit):
                config(builds, self.target)


if __name__ == "__main__":
    unittest.main()
