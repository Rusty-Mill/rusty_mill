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


class Repair(unittest.TestCase):
    OLD = suite()
    FIXED = GOOD + "# empty groups handled\n"

    def run_with(self, replies: list[str], rounds: int = 3):
        it = iter(replies)
        with tempfile.TemporaryDirectory() as d, mock.patch.object(g, "chat", lambda *a, **k: next(it)), mock.patch("builtins.print"):
            return g.repair("h:1", g.Models("a", "r"), "id: x\n", self.OLD, "safety.py", "crashes on no groups", rounds, g.Log(Path(d)))

    def test_only_the_target_changes_even_if_the_author_rewrites_others(self):
        out = self.run_with([reply(suite(**{"safety.py": self.FIXED, "match.py": GOOD + "# drift\n"})), "CLEAN"])
        self.assertEqual(out, suite(**{"safety.py": self.FIXED}))

    def test_a_reply_without_the_target_is_retried(self):
        partial = reply({"match.py": GOOD})
        self.assertEqual(self.run_with([partial, reply(suite(**{"safety.py": self.FIXED})), "CLEAN"])["safety.py"], self.FIXED)

    def test_flags_on_other_files_are_ignored(self):
        out = self.run_with([reply(suite(**{"safety.py": self.FIXED})), "FLAG match.py one-design"], rounds=1)
        self.assertEqual(out["safety.py"], self.FIXED)

    def test_flags_on_the_target_go_another_round_then_none(self):
        self.assertIsNone(self.run_with([reply(suite(**{"safety.py": self.FIXED})), "FLAG safety.py other-hint"], rounds=1))

    def test_feedback_carries_defect_suite_and_target_flags_only(self):
        text = g.repair_feedback("safety.py", "crashes on no groups", suite(), [("safety.py", "one-design"), ("match.py", "other-hint")])
        self.assertIn("- safety.py: crashes on no groups", text)
        self.assertIn("flagged safety.py for: one-design", text)
        self.assertNotIn("other-hint", text.split("# Defect")[1])
        self.assertEqual(g.parse_files(text), suite())

    def test_cli_refuses_repair_without_from_or_with_a_multiline_defect(self):
        with mock.patch.dict("os.environ", {"LLAMA_SWAP": "h:1"}), mock.patch("sys.stderr"):
            base = ["--intent", "i", "--out", "o", "--log", "l", "--repair", "safety.py"]
            self.assertEqual(g.main(base + ["--defect", "x"]), 1)
            self.assertEqual(g.main(base + ["--from", "f", "--defect", "a\nb"]), 1)


CRLF = GOOD.replace("\n", "\r\n")
ODD_JSON = b'{"b" :1,  "a":[ 1,2 ]}'  # valid, not what json.dumps would write, no trailing newline


def make_suite(root: Path, files: dict[str, str], profiles: bytes = ODD_JSON) -> None:
    root.mkdir(parents=True)
    for f, t in files.items():
        (root / f).write_bytes(t.encode())
    g.sidecar(root).write_bytes(profiles)


def snapshot(d: Path) -> dict[str, bytes]:
    return {str(p.relative_to(d)): p.read_bytes() for p in sorted(d.rglob("*")) if p.is_file()}


class ReadSuite(unittest.TestCase):
    def test_captures_bytes_as_they_are(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d) / "holdout"
            make_suite(root, suite(**{"match.py": CRLF}))
            got = g.read_suite(root)
            self.assertEqual(got.files["match.py"], CRLF.encode())
            self.assertEqual(got.profiles, ODD_JSON)
            self.assertEqual(got.text()["match.py"], CRLF)

    def test_refuses_a_missing_or_unreadable_profile_set(self):
        with tempfile.TemporaryDirectory() as d:
            make_suite(Path(d) / "bad", suite(), b"{not json")
            with self.assertRaises(SystemExit):
                g.read_suite(Path(d) / "bad")
            (Path(d) / "lone").mkdir()
            for f in g.FILES:
                (Path(d) / "lone" / f).write_text(GOOD)
            with self.assertRaises(SystemExit):
                g.read_suite(Path(d) / "lone")


class RepairCli(unittest.TestCase):
    """Offline: no provider is called; `chat` is replaced by canned replies."""

    def test_only_the_target_changes_and_the_input_is_untouched(self):
        fixed = GOOD + "# empty groups handled\n"
        replies = iter([reply(suite(**{"safety.py": fixed, "match.py": GOOD + "# drift\n"})), "CLEAN"])
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            src, out = d / "holdout", d / "holdout-v2"
            make_suite(src, suite(**{"match.py": CRLF}))
            (d / "INTENT.md").write_text("id: x\n")
            before = snapshot(d)
            argv = ["--intent", str(d / "INTENT.md"), "--from", str(src), "--repair", "safety.py",
                    "--defect", "crashes on no groups", "--out", str(out), "--log", str(d / "log")]
            with mock.patch.dict("os.environ", {"LLAMA_SWAP": "h:1"}), \
                    mock.patch.object(g, "chat", lambda *a, **k: next(replies)), \
                    mock.patch("builtins.print") as said:
                self.assertEqual(g.main(argv), 0)
            after = snapshot(d)
            self.assertEqual({k: v for k, v in after.items() if k in before}, before)  # input untouched
            for f in g.FILES:
                want = fixed.encode() if f == "safety.py" else before[f"holdout/{f}"]
                self.assertEqual(after[f"holdout-v2/{f}"], want, f)
            self.assertEqual(after["holdout-v2.profiles.json"], ODD_JSON)
            lines = [c.args[0] for c in said.call_args_list if c.args]
            for f in g.FILES:
                [l] = [l for l in lines if l.startswith(f + " ")]
                b = after[f"holdout-v2/{f}"]
                self.assertIn(g.hashlib.sha256(b).hexdigest(), l)
                self.assertEqual(l.endswith("(unchanged)"), f != "safety.py", l)
            [p] = [l for l in lines if l.startswith("profiles ")]
            self.assertIn(g.hashlib.sha256(ODD_JSON).hexdigest(), p)
            self.assertTrue(p.endswith("(unchanged)"))


class WriteRepaired(unittest.TestCase):
    def test_refuses_a_non_empty_root(self):
        with tempfile.TemporaryDirectory() as d:
            src = g.Published({f: GOOD.encode() for f in g.FILES}, ODD_JSON)
            out = Path(d) / "out"
            out.mkdir()
            (out / "x").write_text("")
            with self.assertRaises(SystemExit):
                g.write_repaired(out, src, "safety.py", GOOD)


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
