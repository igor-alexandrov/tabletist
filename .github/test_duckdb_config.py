"""Check the native dependency handoff in CI."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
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

    def test_native_jobs_reuse_the_archive_and_keep_only_link_inputs(self):
        script = Path(__file__).resolve().with_name("standalone-duckdb.sh")
        for os_name in ["Windows", "macOS"]:
            with self.subTest(os=os_name), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / ".github").symlink_to(script.parent, target_is_directory=True)
                cfg = root / ".cargo/config.toml"
                cfg.parent.mkdir()
                cfg.write_text('[build]\njobs = 2\n')
                out = root / "target/debug/build/libduckdb-sys-test/out"
                out.mkdir(parents=True)
                for name in ["duckdb.lib", "libduckdb.a", "bindgen.rs", "part.obj", "part.o"]:
                    (out / name).touch()
                build = dict(self.build, out_dir=str(out), linked_paths=["native=" + str(out)])
                (root / "message").write_text(json.dumps(build))
                cargo = root / "cargo"
                cargo.write_text(
                    '#!/bin/sh\n'
                    'test "$*" = "check --locked -p libduckdb-sys --message-format=json-render-diagnostics" '
                    '|| exit 1\ncat message\n'
                )
                cargo.chmod(0o755)
                # Exercise the actual job script without building C++ in quality.
                env = dict(
                    os.environ, RUNNER_OS=os_name, RUNNER_TEMP=tmp,
                    PATH=tmp + os.pathsep + os.environ["PATH"], GITHUB_ACTIONS="true",
                    GITHUB_JOB="standalone-" + os_name.lower(),
                )
                subprocess.run(["bash", script], cwd=root, env=env, check=True)
                parsed = tomllib.loads(cfg.read_text())
                self.assertEqual(parsed["build"]["jobs"], 2)
                host = subprocess.check_output(["rustc", "--print", "host-tuple"], text=True).strip()
                self.assertEqual(parsed["target"][host]["duckdb"]["rustc-env"]["OUT_DIR"], str(out))
                self.assertEqual(
                    {p.name for p in out.iterdir()}, {"duckdb.lib", "libduckdb.a", "bindgen.rs"}
                )
                if os_name == "Windows":
                    for profile in ["dev", "test"]:
                        self.assertFalse(parsed["profile"][profile]["package"]["*"]["debug"])
                else:
                    self.assertNotIn("profile", parsed)

    def test_other_jobs_cannot_install_an_override(self):
        script = Path(__file__).resolve().with_name("standalone-duckdb.sh")
        with tempfile.TemporaryDirectory() as tmp:
            env = dict(os.environ, GITHUB_ACTIONS="true", GITHUB_JOB="release")
            run = subprocess.run(["bash", script], cwd=tmp, env=env, capture_output=True)
            self.assertNotEqual(run.returncode, 0)
            self.assertIn(b"Only for native standalone jobs", run.stderr)

    def test_missing_or_ambiguous_output_fails(self):
        for builds in ([], [self.build, self.build]):
            with self.assertRaises(SystemExit):
                config(builds, self.target)


if __name__ == "__main__":
    unittest.main()
