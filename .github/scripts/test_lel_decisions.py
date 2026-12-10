import tempfile
import unittest
from pathlib import Path
from unittest import mock

import lel_decisions as d

LOG = "| D1 | a | x |\n| D2 | b | x |\n\n## D1. a\n\n## D2. b\n"
NEW = ("| D~lel:9:one | c | x |\n| D~lel:9:two.v | e | x |\n\n## D~lel:9:one. c\n**Key.** lel:9:one\n"
       "See D~lel:9:two.v and D1.\n\n## D~lel:9:two.v. e\n**Key.** lel:9:two.v\n")


class Check(unittest.TestCase):
    def test_clean_log_passes(self) -> None:
        self.assertEqual(d.check(LOG, True), [])

    def test_duplicate_and_unmatched(self) -> None:
        errs = d.check(LOG + "| D2 | dup | x |\n## D3. orphan\n", False)
        self.assertIn("duplicate index row D2", errs)
        self.assertIn("D3 has no index row", errs)

    def test_pending_allowed_in_pr_not_final(self) -> None:
        self.assertEqual(d.check(LOG + NEW, False), [])
        self.assertTrue(any("still pending" in e for e in d.check(LOG + NEW, True)))

    def test_orphan_prose_reference(self) -> None:
        errs = d.check(LOG + "Text cites D~lel:1:ghost here.\n", False)
        self.assertEqual(errs, ["DECISIONS.md: D~lel:1:ghost has no index row"])

    def test_orphan_and_pending_in_reference_file(self) -> None:
        others = {"1236/NOTE.md": "see D~lel:9:one and D~lel:9:gone"}
        errs = d.check(LOG + NEW, False, others)
        self.assertEqual(errs, ["1236/NOTE.md: D~lel:9:gone has no index row"])
        self.assertIn("1236/NOTE.md: D~lel:9:one is still pending: run stamp", d.check(LOG + NEW, True, others))

    def test_syntax_examples_are_not_references(self) -> None:
        self.assertEqual(d.check(LOG + "Write `D~<key>` and D~key.\n", True), [])

    def test_number_taken_by_another_decision_is_rejected_amendments_pass(self) -> None:
        base = LOG + "| D3 | y | x |\n\n## D3. y\n**Key.** lel:1:y\nbody\n"
        mine = LOG + "| D3 | x | x |\n\n## D3. x\n**Key.** lel:1:x\nbody\n"
        amended = base.replace("body", "body, amended")
        self.assertEqual(d.check(amended, True, None, base), [])
        self.assertIn("D3 is lel:1:x here but lel:1:y on main: unstamp, merge main, stamp",
                      d.check(mine, True, None, base))

    def test_new_pending_entry_needs_its_own_unique_key(self) -> None:
        keyless = LOG + "| D~lel:9:a | c | x |\n\n## D~lel:9:a. c\n"
        self.assertEqual(d.check(keyless, False), ["D~lel:9:a has no **Key.** line"])
        wrong = keyless + "**Key.** lel:9:b\n"
        self.assertEqual(d.check(wrong, False), ["D~lel:9:a has **Key.** lel:9:b, expected lel:9:a"])
        dup = LOG + "| D~lel:9:a | c | x |\n\n## D~lel:9:a. c\n**Key.** lel:9:a\n\n## D2. b\n**Key.** lel:9:a\n"
        self.assertIn("key lel:9:a is used by D2, D~lel:9:a", d.check(dup, False))
        old = LOG.replace("## D1. a\n", "## D1. a\n**Key.** lel:1:old\n")
        both = old + "| D3 | n | x |\n\n## D3. n\n**Key.** lel:1:old\n"
        self.assertEqual(d.check(both, True, None, old), ["key lel:1:old is used by D1, D3"])

    def test_newly_numbered_keyless_rejected_historical_keyless_kept(self) -> None:
        base = LOG
        self.assertEqual(d.check(LOG, True, None, base), [])  # D1, D2 are keyless history
        new = LOG + "| D3 | n | x |\n\n## D3. n\n"
        self.assertEqual(d.check(new, True, None, base),
                         ["D3 is newly numbered but has no **Key.**: it could not be unstamped"])
        keyed_base = LOG + "| D3 | y | x |\n\n## D3. y\n**Key.** lel:1:y\n"
        self.assertIn("D3 is keyless here but lel:1:y on main: unstamp, merge main, stamp",
                      d.check(new, True, None, keyed_base))

    def test_stale_stamp_against_base(self) -> None:
        mine = LOG + "| D3 | mine | x |\n\n## D3. mine\n**Key.** lel:1:mine\n"
        self.assertEqual(d.check(mine, True, None, LOG), [])
        self.assertIn("D3 is new but not above main's D4: unstamp, merge main, stamp",
                      d.check(mine, True, None, LOG + "| D4 | y | x |\n"))

    def test_global_numbers_pass_without_a_key_and_skip_the_stale_stamp_check(self) -> None:
        glob = LOG + "| D1005 | g | x |\n\n## D1005. g\nbody\n"
        self.assertEqual(d.check(glob, True, None, LOG), [])
        # a legacy-range row on main does not make a lower global number "stale"
        self.assertEqual(d.check(glob, True, None, LOG + "| D1004 | h | x |\n"), [])


class Stamp(unittest.TestCase):
    def tree(self) -> Path:
        root = Path(tempfile.mkdtemp())
        base = root / d.LOG.parent
        (base / "1236").mkdir(parents=True)
        (root / d.LOG).write_text(LOG + NEW)
        (base / "1236" / "NOTE.md").write_text("cites D~lel:9:two.v\n")
        self.addCleanup(lambda: __import__("shutil").rmtree(root))
        return root

    def test_numbers_follow_highest_of_base_and_file_in_row_order(self) -> None:
        mapping = d.stamp(LOG + NEW, LOG + "| D7 | main took it | x |\n")
        self.assertEqual(mapping, {"D~lel:9:one": "D8", "D~lel:9:two.v": "D9"})

    def test_tree_stamp_rewrites_prose_and_reference_files(self) -> None:
        root = self.tree()
        d.stamp_tree(root, LOG)
        log = (root / d.LOG).read_text()
        self.assertIn("## D3. c\n**Key.** lel:9:one\nSee D4 and D1.", log)
        self.assertEqual((root / d.LOG.parent / "1236/NOTE.md").read_text(), "cites D4\n")
        self.assertEqual(d.check(log, True), [])

    def test_interrupted_stamp_is_finished_by_a_rerun(self) -> None:
        root = self.tree()
        real = d.write_atomic
        def die_on_log(path: Path, text: str) -> None:
            if path == root / d.LOG:
                raise OSError("disk full")
            real(path, text)
        with mock.patch.object(d, "write_atomic", die_on_log), self.assertRaises(OSError):
            d.stamp_tree(root, LOG)
        self.assertIn("D~lel:9:one", (root / d.LOG).read_text())  # index still pending
        self.assertEqual(d.stamp_tree(root, LOG), {"D~lel:9:one": "D3", "D~lel:9:two.v": "D4"})
        self.assertEqual((root / d.LOG.parent / "1236/NOTE.md").read_text(), "cites D4\n")
        self.assertEqual(d.check((root / d.LOG).read_text(), True), [])

    def test_interrupted_stamp_refuses_a_changed_base_then_unstamp_restores(self) -> None:
        root = self.tree()
        real = d.write_atomic
        def die_on_log(path: Path, text: str) -> None:
            if path == root / d.LOG:
                raise OSError("disk full")
            real(path, text)
        with mock.patch.object(d, "write_atomic", die_on_log), self.assertRaises(OSError):
            d.stamp_tree(root, LOG)
        self.assertTrue((root / d.MARK).exists())
        with self.assertRaises(SystemExit):
            d.stamp_tree(root, LOG + "| D3 | main moved | x |\n")
        d.unstamp_tree(root, LOG)
        self.assertEqual((root / d.LOG.parent / "1236/NOTE.md").read_text(), "cites D~lel:9:two.v\n")
        self.assertFalse((root / d.MARK).exists())
        self.assertEqual(d.stamp_tree(root, LOG + "| D3 | main moved | x |\n"),
                         {"D~lel:9:one": "D4", "D~lel:9:two.v": "D5"})

    def test_unstamp_after_finished_stamp_then_restamp_over_a_moved_main(self) -> None:
        root = self.tree()
        d.stamp_tree(root, LOG)
        self.assertEqual(d.unstamp_tree(root, LOG), {"D3": "D~lel:9:one", "D4": "D~lel:9:two.v"})
        self.assertEqual((root / d.LOG).read_text(), LOG + NEW)
        keyed = ("| D~lel:9:one | c | x |\n\n## D~lel:9:one. c\n**Key.** lel:9:one\nSee D~lel:9:one.\n")
        (root / d.LOG).write_text(LOG + keyed)
        d.stamp_tree(root, LOG)
        self.assertEqual(d.unstamp_tree(root, LOG), {"D3": "D~lel:9:one"})
        self.assertIn("See D~lel:9:one.", (root / d.LOG).read_text())
        self.assertEqual(d.stamp_tree(root, LOG + "| D3 | main | x |\n"), {"D~lel:9:one": "D4"})

    def test_stamp_refuses_a_keyless_pending_entry_before_writing(self) -> None:
        root = self.tree()
        (root / d.LOG).write_text(LOG + NEW.replace("**Key.** lel:9:one\n", ""))
        with self.assertRaises(SystemExit):
            d.stamp_tree(root, LOG)
        self.assertFalse((root / d.MARK).exists())
        self.assertIn("D~lel:9:two.v", (root / d.LOG.parent / "1236/NOTE.md").read_text())

    def test_interruption_after_the_log_write_is_recognised_as_complete(self) -> None:
        root = self.tree()
        with mock.patch.object(Path, "unlink", side_effect=OSError("killed")), self.assertRaises(OSError):
            d.stamp_tree(root, LOG)
        self.assertTrue((root / d.MARK).exists())
        self.assertEqual(d.stamp_tree(root, LOG), {"D~lel:9:one": "D3", "D~lel:9:two.v": "D4"})
        self.assertFalse((root / d.MARK).exists())
        self.assertEqual(d.check((root / d.LOG).read_text(), True), [])

    def test_global_numbers_are_ignored_by_stamp_and_unstamp(self) -> None:
        glob = "| D1005 | g | x |\n\n## D1005. g\n**Key.** lel:9:g\n"
        self.assertEqual(d.numbers(LOG + glob), [1, 2])
        self.assertEqual(d.stamp(LOG + glob + NEW, LOG + glob), {"D~lel:9:one": "D3", "D~lel:9:two.v": "D4"})
        root = self.tree()
        (root / d.LOG).write_text(LOG + glob)
        self.assertEqual(d.unstamp_tree(root, LOG), {})
        self.assertIn("D1005", (root / d.LOG).read_text())

    def test_stamp_refuses_to_reach_the_global_range_before_writing(self) -> None:
        full = LOG + "| D1000 | last local | x |\n"
        with self.assertRaises(SystemExit):
            d.stamp(full + NEW, full)
        root = self.tree()
        (root / d.LOG).write_text(full + NEW)
        with self.assertRaises(SystemExit):
            d.stamp_tree(root, full)
        self.assertFalse((root / d.MARK).exists())
        self.assertIn("D~lel:9:two.v", (root / d.LOG.parent / "1236/NOTE.md").read_text())
        self.assertEqual(d.stamp(LOG + "| D998 | x | x |\n" + NEW, LOG), {"D~lel:9:one": "D999", "D~lel:9:two.v": "D1000"})

    def test_nothing_pending_is_a_noop(self) -> None:
        self.assertEqual(d.stamp(LOG, LOG), {})


if __name__ == "__main__":
    unittest.main()
