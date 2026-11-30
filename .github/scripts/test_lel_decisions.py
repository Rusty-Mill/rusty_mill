import unittest

import lel_decisions as d

LOG = "| D1 | a | x |\n| D2 | b | x |\n\n## D1. a\n\n## D2. b\n"
NEW = "| D~lel:9:one | c | x |\n| D~lel:9:two.v | e | x |\n\n## D~lel:9:one. c\nSee D~lel:9:two.v and D1.\n\n## D~lel:9:two.v. e\n"


class LelDecisions(unittest.TestCase):
    def test_clean_log_passes(self) -> None:
        self.assertEqual(d.check(LOG, True), [])

    def test_duplicate_and_unmatched(self) -> None:
        errs = d.check(LOG + "| D2 | dup | x |\n## D3. orphan\n", False)
        self.assertIn("duplicate index row D2", errs)
        self.assertIn("D3 has no index row", errs)

    def test_pending_allowed_in_pr_not_final(self) -> None:
        self.assertEqual(d.check(LOG + NEW, False), [])
        self.assertEqual(len(d.check(LOG + NEW, True)), 2)

    def test_stamp_uses_highest_of_base_and_file_in_order(self) -> None:
        base = LOG + "| D7 | main took it | x |\n"
        mapping, out = d.stamp(LOG + NEW, base)
        self.assertEqual(mapping, {"D~lel:9:one": "D8", "D~lel:9:two.v": "D9"})
        self.assertIn("## D8. c\nSee D9 and D1.", out)
        self.assertEqual(d.check(out, True), [])

    def test_stamp_without_pending_is_a_noop(self) -> None:
        self.assertEqual(d.stamp(LOG, LOG), ({}, LOG))


if __name__ == "__main__":
    unittest.main()
