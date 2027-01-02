import fcntl
import hashlib
import json
import os
import sys
import tempfile
import types
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import audit
import duckdb_phase as phase

CAMPAIGN = {"schema": phase.SCHEMA, "blocks": 2}


def samples(value):
    return [
        {"scenario": "s", "operation": "discovery", "warmup": warmup, "metrics": {"wall_ms": ms}}
        for warmup, ms in ((True, 999), (False, value), (False, value + 1))
    ]


class Folder(unittest.TestCase):
    def setUp(self):
        made = tempfile.TemporaryDirectory()
        self.addCleanup(made.cleanup)
        self.folder = made.name


COMMIT = "a" * 40
COMPILER = "rustc 1\nhost: x\n"


class Roles(Folder):
    def setUp(self):
        super().setUp()
        patched = mock.patch.object(phase, "git", lambda *words: "t" * 40)
        patched.start()
        self.addCleanup(patched.stop)

    def role(self, folder, role, lines=None, commit=COMMIT, toolchain=COMPILER, **bodies):
        """A role's folder, whole unless told otherwise."""
        path = os.path.join(self.folder, folder)
        os.makedirs(path, exist_ok=True)
        bodies = {name: b"PHASE4822 {" if role == "diagnostic" else b"plain" for name in phase.REQUIRED[role]} | bodies
        for name, body in bodies.items():
            with open(os.path.join(path, name), "wb") as file:
                file.write(body)
        named = [f"{hashlib.sha256(bodies[name]).hexdigest()}  /elsewhere/{name}" for name in sorted(phase.REQUIRED[role])]
        for name, text in (("hashes", "\n".join(named if lines is None else lines(named)) + "\n"), ("rev", commit + "\n"), ("toolchain", toolchain)):
            with open(os.path.join(path, name), "w") as file:
                file.write(text)
        if role == "diagnostic":
            open(os.path.join(path, "diagnostic.patch"), "w").close()
        return path

    def refused(self, words, path, role="parent"):
        with self.assertRaises(SystemExit) as said:
            phase.manifest(path, role)
        self.assertIn(words, str(said.exception))

    def test_a_whole_role_says_its_programs_and_its_source(self):
        said = phase.manifest(self.role("p", "parent"), "parent")
        self.assertEqual(said["programs"].keys(), {"tabletist", "tabletist-cli"})
        self.assertEqual((said["commit"], said["tree"]), (COMMIT, "t" * 40))
        self.assertEqual(said["toolchain"], COMPILER.splitlines())

    def test_programs_lacking_twice_or_unknown_are_refused(self):
        self.refused("and no other", self.role("a", "parent", lambda lines: lines[:1]))
        self.refused("twice", self.role("b", "parent", lambda lines: [*lines, lines[0]]))
        self.refused("twice", self.role("c", "parent", lambda lines: [*lines, "0" * 64 + "  tabletist"]))
        self.refused("and no other", self.role("d", "parent", lambda lines: [*lines, "0" * 64 + "  another"]))
        self.refused("a line that is none", self.role("e", "parent", lambda lines: [*lines, "junk"]))

    def test_a_program_or_a_source_that_is_not_as_said_is_refused(self):
        path = self.role("p", "parent")
        with open(os.path.join(path, "tabletist"), "wb") as file:
            file.write(b"another")
        self.refused("not the file", path)
        os.unlink(os.path.join(path, "tabletist"))
        self.refused("not the file", path)
        self.refused("no commit", self.role("q", "parent", commit="main"))
        path = self.role("r", "parent")
        os.unlink(os.path.join(path, "rev"))
        self.refused("rev is lacking", path)

    def test_the_diagnostic_program_is_no_role_of_a_campaign(self):
        diagnostic = self.role("d", "diagnostic")
        self.assertIn("diagnostic.patch", phase.manifest(diagnostic, "diagnostic"))
        self.refused("and no other", diagnostic, "candidate")
        # Under the right names it is known by what it holds.
        self.refused("the diagnostic one", self.role("e", "candidate", **{"tabletist-cli": b"x PHASE4822 {"}), "candidate")
        self.refused("not a diagnostic one", self.role("f", "diagnostic", **{"tabletist-cli": b"plain"}), "diagnostic")
        path = self.role("g", "candidate")
        open(os.path.join(path, "diagnostic.patch"), "w").close()
        self.refused("has a diagnostic.patch", path, "candidate")

    def test_a_copy_is_held_to_what_the_work_began_with(self):
        path = self.role("p", "parent")
        programs = phase.manifest(path, "parent")["programs"]
        clock = os.path.join(self.folder, "clock")
        open(clock, "w").close()
        with mock.patch.object(phase, "WORK", self.folder):
            phase.copied(path, os.path.join(self.folder, "one"), programs)
            # The program and its line changed together, so that they agree.
            self.role("p", "parent", tabletist=b"another")
            phase.manifest(path, "parent")
            with self.assertRaises(SystemExit):
                phase.copied(path, os.path.join(self.folder, "two"), programs)

    def test_a_pair_is_of_one_compiler_and_says_its_change(self):
        pair = lambda parent, candidate: phase.paired(types.SimpleNamespace(parent=parent, candidate=candidate))
        parent, changed = self.role("p", "parent"), self.role("c", "candidate", tabletist=b"another")
        self.assertEqual(pair(parent, parent)["candidate"]["role"], "candidate")
        with self.assertRaises(SystemExit):
            pair(parent, changed)
        open(os.path.join(changed, "source.patch"), "w").close()
        self.assertIn("source.patch", pair(parent, changed)["candidate"])
        with self.assertRaises(SystemExit):
            pair(parent, self.role("o", "candidate", toolchain="rustc 2\n"))

    def test_each_role_goes_first_in_every_other_block(self):
        self.assertEqual([phase.order(block)[0] for block in range(4)], ["parent", "candidate"] * 2)
        self.assertEqual(set(phase.order(1)), set(phase.ROLES))


def answer(columns, rows, **of):
    shown = [{"name": name, "kind": kind, "type": type_} for name, (kind, type_) in columns]
    return {"exit": 0, "stderr": "", "stdout": {"columns": shown, "rows": rows, "row_count": len(rows), "truncated": False, "took_ms": 1, **of}}


def refusal(code, exit_):
    return {"exit": exit_, "stdout": "", "stderr": {"error": {"code": code, "message": "why"}}}


class Contracts(unittest.TestCase):
    WANT = {"SELECT 1": {"json": audit.audit_inside.digest(["one"], [[1]])}}

    def wrong(self, name, result, engine="large"):
        return phase.wrong(name, engine, result, self.WANT)

    def setUp(self):
        # The audit looks its expected answers up as it names its commands.
        known = {name: {"json": None, "csv": None} for name in audit.audit_inside.QUERIES}
        patched = mock.patch.object(audit.audit_inside, "expected", lambda: known)
        patched.start()
        self.addCleanup(patched.stop)

    def test_every_timed_command_is_compared_too(self):
        for engine in phase.ENGINES:
            commands = phase.asks(["cli"])
            every = audit.audit_inside.operations(["cli"], "shop", "shop", engine != "sqlite")
            for name in (*phase.DISCOVERY, *phase.INVESTIGATION, *(f"query: {name}" for name in phase.ORDINARY)):
                self.assertEqual(commands[name], every[name][0])
        for name in phase.INVESTIGATION + tuple(f"query: {name}" for name in phase.ORDINARY):
            self.assertTrue(not name.startswith("query: ") or name.removeprefix("query: ") in phase.SHAPES)

    def test_the_workflows_are_the_audits(self):
        flows = audit.audit_inside.workflows(["cli"], "shop", "shop", True)
        commands = phase.asks(["cli"])
        for name, theirs in (("discovery", "orient"), ("investigation", "investigate")):
            self.assertEqual([commands[step] for step in phase.TIMED[name]], [step[0] for step in flows[theirs]])

    def test_two_roles_that_fail_alike_do_not_pass(self):
        failed = {f"{program}|{engine}|{name}": {"exit": 2, "stdout": "", "stderr": "usage"}
                  for program in phase.PROGRAMS for engine in phase.ENGINES for name in phase.asks([])}
        self.assertEqual(phase.differences(failed, dict(failed)), [])
        self.assertEqual(phase.broken(failed, self.WANT).keys(), failed.keys())
        self.assertEqual(set(phase.broken({}, self.WANT).values()), {"is lacking"})

    def test_an_answers_values_and_types_are_checked(self):
        one = [("one", phase.I)]
        self.assertIsNone(self.wrong("query: SELECT 1", answer(one, [[1]])))
        for bad in (
            answer(one, [[2]]), answer(one, [["1"]]), answer(one, [[True]]), answer(one, [[1.0]]), answer([("one", phase.B)], [[1]]),
            answer([("two", phase.I)], [[1]]), answer(one, [[1]], truncated=True), answer(one, [[1]], row_count=2), answer(one, [[1]], took_ms=None),
            answer(one, [[1]], more=1), {**answer(one, [[1]]), "exit": 1}, {**answer(one, [[1]]), "stderr": "a note"}, refusal("query_failed", 6),
        ):
            self.assertIsNotNone(self.wrong("query: SELECT 1", bad), bad)

    def test_what_is_listed_is_exactly_what_is_served(self):
        tables = lambda names: {"exit": 0, "stderr": "", "stdout": {"schema": "sales", "tables": [
            {"schema": "sales", "name": name, "kind": "table", "rows_estimate": 3} for name in names]}}
        names = phase.table_names("large", "sales")
        self.assertEqual(len(names), 50)
        self.assertIsNone(self.wrong("tables of a schema", tables(names)))
        self.assertIsNotNone(self.wrong("tables of a schema", tables(names[1:])))
        # A view or a table with a generated column, let through.
        self.assertIsNotNone(self.wrong("tables of a schema", tables(["g000", *names])))
        self.assertIsNotNone(self.wrong("tables of a schema", tables(["v000", *names])))

    def test_a_refusal_is_of_its_exit_and_code(self):
        self.assertIsNone(self.wrong("a file", refusal("not_allowed", 5)))
        for bad in (refusal("not_allowed", 6), refusal("query_failed", 5), answer([("one", phase.I)], [[1]]),
                    {"exit": 5, "stdout": "", "stderr": "words"}, {**refusal("not_allowed", 5), "stdout": {"rows": []}}):
            self.assertIsNotNone(self.wrong("a file", bad), bad)
        # What only the larger fixture has is refused on the others.
        self.assertEqual(phase.refusal("typed rows", "small"), (6, "query_failed"))
        self.assertIsNone(phase.refusal("typed rows", "large"))


class Parity(unittest.TestCase):
    def test_types_and_lacking_answers_differ(self):
        one = {"a": {"stdout": 1}, "b": {"stdout": {"x": 1, "y": None}}}
        self.assertEqual(phase.differences(one, {"b": {"stdout": {"y": None, "x": 1}}, "a": {"stdout": 1}}), [])
        self.assertEqual(phase.differences(one, {**one, "a": {"stdout": 1.0}}), ["a"])
        self.assertEqual(phase.differences(one, {**one, "a": {"stdout": True}}), ["a"])
        self.assertEqual(phase.differences(one, {"a": one["a"]}), ["b"])

    def test_how_long_an_answer_took_is_no_difference(self):
        at = lambda ms, rows=1: {"a": {"exit": 0, "stdout": {"took_ms": ms, "rows": rows}}}
        self.assertEqual(phase.differences(at(1), at(9)), [])
        self.assertEqual(phase.differences(at(1), at(1, 2)), ["a"])


class Fixture(unittest.TestCase):
    def test_what_the_larger_one_adds(self):
        words = "\n".join(phase.larger())
        self.assertEqual(words.count("CREATE TABLE"), 210)
        self.assertEqual(words.count("CREATE VIEW"), 20)
        self.assertEqual(words.count("GENERATED ALWAYS"), 10)
        self.assertEqual(len(audit.TABLES) + 230, 236)


class Phases(unittest.TestCase):
    def test_the_line_is_found_among_other_words(self):
        self.assertEqual(phase.phases('a note\nPHASE4822 {"main":5,"spans":[["x",1,2]]}\n')["main"], 5)
        with self.assertRaises(ValueError):
            phase.phases("nothing")


class TheLock(Folder):
    def test_it_is_held_for_the_work_and_let_go_for_the_wait(self):
        path = os.path.join(self.folder, "lock")
        open(path, "w").close()

        def free():
            with open(path) as other:
                try:
                    fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    return True
                except BlockingIOError:
                    return False

        seen, calm = [], iter([False, True])
        second = {"compilers": 0, "cpus_busy": 0, "memory_pressure": 0, "swapped_in": 0}
        with (
            mock.patch.object(phase, "LOCK", path),
            mock.patch.object(phase, "quiet", lambda limit: seen.append(("settling", free())) or next(calm)),
            mock.patch.object(phase.time, "sleep", lambda _: seen.append(("waiting", free()))),
            mock.patch.object(audit, "second", lambda: second),
        ):
            answer, seconds, reason = phase.alone(lambda folder: lambda: free())
        self.assertEqual(seen, [("settling", False), ("waiting", True), ("settling", False)])
        self.assertIs(answer, False)
        self.assertTrue(seconds)
        self.assertIsNone(reason)


class Reports(Folder):
    def block(self, number, **of):
        one = {"campaign": self.mark, "block": number, "status": "ok", "samples": {"parent": samples(100), "candidate": samples(50)}, **of}
        audit.keep(os.path.join(self.folder, "run", f"block-{number}.json"), one)

    def setUp(self):
        super().setUp()
        self.mark = audit.begin(os.path.join(self.folder, "run"), CAMPAIGN)

    def test_a_whole_campaign_is_compared_without_its_warm_ups(self):
        self.block(0)
        self.block(1)
        (line,) = phase.summarize(phase.load(os.path.join(self.folder, "run"))[1])
        self.assertEqual((line["parent"]["median"], line["candidate"]["median"]), (100.5, 50.5))
        self.assertEqual((line["parent"]["n"], line["verdict"]), (4, "improvement"))

    def test_a_lacking_or_disturbed_or_foreign_block_is_refused(self):
        self.block(0)
        with self.assertRaises(SystemExit):
            phase.load(os.path.join(self.folder, "run"))
        for wrong in ({"status": "disturbed"}, {"campaign": "another"}):
            self.block(1, **wrong)
            with self.assertRaises(SystemExit):
                phase.load(os.path.join(self.folder, "run"))
            os.unlink(os.path.join(self.folder, "run", "block-1.json"))


if __name__ == "__main__":
    unittest.main()
