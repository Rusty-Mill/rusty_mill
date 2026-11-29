#!/usr/bin/python3
"""Tests for holdout_gen.py: python3 -m unittest holdout_gen_test (from this dir)."""
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import holdout_gen as g

GOOD = 'import subprocess, json\nsubprocess.run(["seam/run", "scan"])\n'


def reply(files: dict[str, str]) -> str:
    return "".join(f"=== FILE: {n} ===\n{t.rstrip(chr(10))}\n=== END FILE ===\n" for n, t in files.items())


def suite(**over: str) -> dict[str, str]:
    files = {f: GOOD for f in g.FILES}
    files.update(over)
    return files


class Parse(unittest.TestCase):
    def test_round_trips_the_four_files(self):
        self.assertEqual(g.parse_files(reply(suite())), suite())

    def test_text_outside_blocks_is_ignored(self):
        self.assertEqual(g.parse_files("Sure!\n" + reply(suite()) + "\nDone."), suite())

    def test_no_blocks_is_empty(self):
        self.assertEqual(g.parse_files("no files here"), {})


class Problems(unittest.TestCase):
    def test_a_good_suite_has_none(self):
        self.assertEqual(g.problems(suite()), [])

    def test_missing_and_extra_files_are_named(self):
        files = suite()
        del files["resume.py"]
        files["helper.py"] = GOOD
        self.assertEqual(g.problems(files), ["missing files: resume.py", "unexpected files: helper.py"])

    def test_non_stdlib_import_is_refused(self):
        self.assertEqual(
            g.problems(suite(**{"image.py": "import PIL.Image\n" + GOOD})),
            ["image.py: imports non-stdlib module PIL"],
        )

    def test_relative_import_is_not_counted_as_a_module(self):
        self.assertEqual(g.file_problems("from . import x\n" + GOOD), [])

    def test_syntax_error_names_the_line_not_the_code(self):
        self.assertEqual(g.file_problems("x = (\n"), ["syntax error at line 1"])

    def test_a_script_that_never_calls_the_seam_is_refused(self):
        self.assertEqual(g.file_problems("print('hi')\n"), ["never calls seam/run"])

    def test_oversized_file_is_refused(self):
        self.assertEqual(g.file_problems("#" * (g.MAX_FILE_BYTES + 1)), [f"over {g.MAX_FILE_BYTES} bytes"])


class Flags(unittest.TestCase):
    def test_clean(self):
        self.assertEqual(g.parse_flags("CLEAN\n"), [])

    def test_flags(self):
        self.assertEqual(
            g.parse_flags("FLAG match.py beyond-contract\nFLAG image.py one-design\n"),
            [("match.py", "beyond-contract"), ("image.py", "one-design")],
        )

    def test_unknown_category_or_file_or_prose_is_malformed(self):
        for bad in ("FLAG match.py ugly", "FLAG other.py one-design", "Looks fine to me", "", "CLEAN\nFLAG match.py other-hint"):
            self.assertIsNone(g.parse_flags(bad), bad)


class Feedback(unittest.TestCase):
    def test_empty_without_flags(self):
        self.assertEqual(g.feedback([], suite()), "")

    def test_names_files_and_categories_and_carries_the_last_suite(self):
        text = g.feedback([("match.py", "one-design"), ("match.py", "beyond-contract")], suite())
        self.assertIn("- match.py: beyond-contract, one-design", text)
        self.assertEqual(g.parse_files(text), suite())


class ProfileSet(unittest.TestCase):
    def test_one_holdout_profile_per_file_reading_the_suite_root_from_the_env(self):
        ps = g.profile_set(["/opt/rust"], [("CARGO_HOME", "/srv/mirror")])
        self.assertEqual([p["name"] for p in ps["profiles"]], ["holdout:match", "holdout:image", "holdout:safety", "holdout:resume"])
        self.assertEqual(ps["profiles"][0]["args"], ["-c", 'exec python3 -I "$BBP_HOLDOUT/match.py"'])
        self.assertIn("/opt/rust", ps["read_roots"])
        self.assertIn(["CARGO_HOME", "/srv/mirror"], ps["env"])
        self.assertEqual(ps["limits"]["wall_secs"], 900)
        self.assertEqual(ps["limits"]["memory_bytes"], 4 << 30)


class Generate(unittest.TestCase):
    def run_with(self, replies: list[str], rounds: int = 3):
        it = iter(replies)
        with tempfile.TemporaryDirectory() as d, mock.patch.object(g, "chat", lambda *a, **k: next(it)), mock.patch("builtins.print"):
            return g.generate("h:1", g.Models("a", "r"), "id: x\n", rounds, g.Log(Path(d)))

    def test_clean_first_round(self):
        self.assertEqual(self.run_with([reply(suite()), "CLEAN"]), suite())

    def test_flagged_then_clean(self):
        fixed = suite(**{"match.py": GOOD + "# v2\n"})
        self.assertEqual(self.run_with([reply(suite()), "FLAG match.py one-design", reply(fixed), "CLEAN"]), fixed)

    def test_unusable_author_reply_is_retried(self):
        self.assertEqual(self.run_with(["nonsense", reply(suite()), "CLEAN"]), suite())

    def test_still_flagged_after_the_last_round_gives_none(self):
        self.assertIsNone(self.run_with([reply(suite()), "FLAG safety.py other-hint"], rounds=1))

    def test_an_author_that_never_produces_a_suite_is_down(self):
        with self.assertRaises(g.ModelDown):
            self.run_with(["x", "y", "z"])


class WriteSuite(unittest.TestCase):
    def test_writes_files_and_profiles_beside_the_root_and_refuses_a_non_empty_root(self):
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / "holdout"
            g.write_suite(out, suite(), g.profile_set([], []))
            self.assertEqual(sorted(p.name for p in out.iterdir()), sorted(g.FILES))
            self.assertTrue((Path(d) / "holdout.profiles.json").is_file())
            with self.assertRaises(SystemExit):
                g.write_suite(out, suite(), g.profile_set([], []))


if __name__ == "__main__":
    unittest.main()
