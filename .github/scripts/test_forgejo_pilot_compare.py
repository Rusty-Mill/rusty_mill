"""Tests for forgejo_pilot_compare.py (card #1672)."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import forgejo_pilot_compare as fpc


def raw(pr: int, *, head: str = "h", base: str = "b", wait: int | None = 60,
        outcome: str = "merged", platform: str | None = None,
        check: float | None = 600.0) -> dict[str, object]:
    started = None if wait is None else f"2026-12-03T10:{wait // 60:02d}:{wait % 60:02d}+00:00"
    return {
        "pr": pr, "head_sha": f"{head}{pr}", "base_sha": base,
        "enqueued_at": "2026-12-03T10:00:00+00:00", "started_at": started,
        "outcome": outcome, "failed_platform": platform, "linux_check_seconds": check,
    }


def entries(*raws: dict[str, object]) -> list[fpc.Entry]:
    return [fpc.parse_entry(r) for r in raws]


class PairTest(unittest.TestCase):
    def test_pairs_same_head_and_base(self) -> None:
        result = fpc.pair(entries(raw(1), raw(2)), entries(raw(1), raw(3)))
        self.assertEqual([p.github.pr for p in result.pairs], [1])
        self.assertEqual((result.github_only, result.forgejo_only), (1, 1))

    def test_base_mismatch_is_counted_not_compared(self) -> None:
        result = fpc.pair(entries(raw(1, base="x")), entries(raw(1, base="y")))
        self.assertEqual(result.pairs, [])
        self.assertEqual(result.base_mismatch, 1)

    def test_new_head_is_a_different_entry(self) -> None:
        result = fpc.pair(entries(raw(1, head="a")), entries(raw(1, head="b")))
        self.assertEqual(result.pairs, [])


class StatsTest(unittest.TestCase):
    def test_p90_nearest_rank(self) -> None:
        self.assertEqual(fpc.p90([float(v) for v in range(1, 11)]), 9.0)
        self.assertEqual(fpc.p90([5.0]), 5.0)
        self.assertIsNone(fpc.p90([]))


class MarksTest(unittest.TestCase):
    def test_all_pass(self) -> None:
        gh = entries(raw(1, wait=600, check=1000), raw(2, wait=600, check=1000,
                     outcome="ejected", platform="linux"))
        fj = entries(raw(1, wait=60, check=500), raw(2, wait=60, check=500))
        text, passed = fpc.report(gh, fj)
        self.assertTrue(passed, text)

    def test_check_time_over_limit_fails(self) -> None:
        gh = entries(raw(1, wait=600, check=1000))
        fj = entries(raw(1, wait=60, check=800))
        names = {m.name: m.passed for m in fpc.marks(fpc.pair(gh, fj).pairs)}
        self.assertFalse(names["Linux check time median (s)"])
        self.assertTrue(names["queue wait p90 (s)"])

    def test_windows_ejection_on_github_does_not_count(self) -> None:
        gh = entries(raw(1, outcome="ejected", platform="windows"))
        fj = entries(raw(1, outcome="ejected", platform="linux"))
        mark = fpc.ejection_mark(fpc.pair(gh, fj).pairs)
        self.assertEqual((mark.github, mark.forgejo), (0.0, 1.0))
        self.assertFalse(mark.passed)

    def test_no_data_fails(self) -> None:
        text, passed = fpc.report([], [])
        self.assertFalse(passed)
        self.assertIn("n/a", text)

    def test_check_time_needs_linux_on_both_sides(self) -> None:
        gh = entries(raw(1, check=None), raw(2, check=1000))
        fj = entries(raw(1, check=10), raw(2, check=900))
        mark = fpc.marks(fpc.pair(gh, fj).pairs)[1]
        self.assertEqual((mark.github, mark.forgejo), (1000.0, 900.0))

    def test_unstarted_entries_skip_wait(self) -> None:
        gh = entries(raw(1, wait=None, outcome="withdrawn"), raw(2, wait=300))
        fj = entries(raw(1, wait=10), raw(2, wait=100))
        mark = fpc.marks(fpc.pair(gh, fj).pairs)[0]
        self.assertEqual((mark.github, mark.forgejo), (300.0, 100.0))


class LoadTest(unittest.TestCase):
    def test_bad_record_names_the_line(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, "gh.jsonl")
            path.write_text(json.dumps(raw(1)) + "\n\n" + '{"pr": 2}\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"gh\.jsonl:3"):
                fpc.load(path)

    def test_unknown_outcome_rejected(self) -> None:
        with self.assertRaises(ValueError):
            fpc.parse_entry(raw(1, outcome="lost"))

    def test_main_exit_codes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            gh, fj = Path(tmp, "gh.jsonl"), Path(tmp, "fj.jsonl")
            gh.write_text(json.dumps(raw(1, wait=600, check=1000)) + "\n", encoding="utf-8")
            fj.write_text(json.dumps(raw(1, wait=60, check=500)) + "\n", encoding="utf-8")
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 0)
            self.assertEqual(fpc.main(["x", str(gh)]), 2)
            self.assertEqual(fpc.main(["x", str(gh), str(Path(tmp, "missing"))]), 2)


if __name__ == "__main__":
    unittest.main()
