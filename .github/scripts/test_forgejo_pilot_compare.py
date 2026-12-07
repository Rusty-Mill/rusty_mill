"""Tests for forgejo_pilot_compare.py (card #1672)."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import forgejo_pilot_compare as fpc

N = fpc.MIN_SAMPLES


def sha(c: str) -> str:
    return c * 40


def raw(attempt: str, pr: int = 1, *, head: str = sha("a"), base: str = sha("b"),
        wait: int | None = 60, outcome: str = "merged", platform: str | None = None,
        check: float | None = 600.0) -> dict[str, object]:
    started = None if wait is None else f"2026-12-03T10:{wait // 60:02d}:{wait % 60:02d}+00:00"
    return {
        "attempt": attempt, "pr": pr, "head_sha": head, "base_sha": base,
        "enqueued_at": "2026-12-03T10:00:00+00:00", "started_at": started,
        "outcome": outcome, "failed_platform": platform, "linux_check_seconds": check,
    }


def entries(*raws: dict[str, object]) -> list[fpc.Entry]:
    return [fpc.parse_entry(r) for r in raws]


def cohort(n: int = N, **kwargs: object) -> list[fpc.Entry]:
    return entries(*(raw(f"a{i}", i + 1, **kwargs) for i in range(n)))  # type: ignore[arg-type]


def write(path: Path, *raws: dict[str, object]) -> Path:
    path.write_text("".join(json.dumps(r) + "\n" for r in raws), encoding="utf-8")
    return path


class PairTest(unittest.TestCase):
    def test_pairs_by_attempt(self) -> None:
        result = fpc.pair(entries(raw("a1"), raw("a2")), entries(raw("a1"), raw("a3")))
        self.assertEqual([p.github.attempt for p in result.pairs], ["a1"])
        self.assertEqual((result.github_only, result.forgejo_only), (1, 1))

    def test_repeated_attempts_on_same_head_pair_separately(self) -> None:
        gh = entries(raw("a1", outcome="ejected", platform="windows"), raw("a2"))
        fj = entries(raw("a2"))
        result = fpc.pair(gh, fj)
        self.assertEqual([p.github.attempt for p in result.pairs], ["a2"])
        self.assertEqual(result.github_only, 1)

    def test_base_or_head_mismatch_is_counted_not_compared(self) -> None:
        result = fpc.pair(entries(raw("a1", base=sha("c")), raw("a2", head=sha("d"))),
                          entries(raw("a1", base=sha("e")), raw("a2", head=sha("f"))))
        self.assertEqual(result.pairs, [])
        self.assertEqual(result.mismatch, 2)


class StatsTest(unittest.TestCase):
    def test_p90_nearest_rank(self) -> None:
        self.assertEqual(fpc.p90([float(v) for v in range(1, 11)]), 9.0)
        self.assertEqual(fpc.p90([5.0]), 5.0)
        self.assertIsNone(fpc.p90([]))


class MarksTest(unittest.TestCase):
    def test_all_pass_with_enough_pairs(self) -> None:
        text, passed = fpc.report(cohort(wait=600, check=1000), cohort(wait=60, check=500))
        self.assertTrue(passed, text)

    def test_too_few_pairs_is_no_data_not_pass(self) -> None:
        text, passed = fpc.report(cohort(N - 1, wait=600, check=1000),
                                  cohort(N - 1, wait=60, check=500))
        self.assertFalse(passed)
        self.assertIn("NO DATA", text)

    def test_low_pairing_coverage_refuses_pass(self) -> None:
        gh = cohort(2 * N, wait=600, check=1000)
        fj = cohort(N, wait=60, check=500)
        text, passed = fpc.report(gh, fj)
        self.assertFalse(passed, text)
        self.assertTrue(all(m.passed for m in fpc.marks(fpc.pair(gh, fj).pairs)))

    def test_pending_shadow_work_cannot_vanish_from_wait_gate(self) -> None:
        gh = cohort(N, wait=600)
        fj = cohort(N // 2, wait=60) + entries(
            *(raw(f"a{i}", i + 1, wait=None, outcome="unfinished") for i in range(N // 2, N)))
        wait = fpc.marks(fpc.pair(gh, fj).pairs)[0]
        self.assertEqual((wait.eligible, wait.used), (N, N // 2))
        self.assertTrue(wait.met)
        self.assertFalse(wait.passed)

    def test_unfinished_pairs_are_not_counted_as_non_ejections(self) -> None:
        gh = cohort(N, outcome="ejected", platform="linux")
        fj = cohort(N, outcome="unfinished")
        mark = fpc.ejection_mark(fpc.pair(gh, fj).pairs)
        self.assertEqual((mark.eligible, mark.used), (N, 0))
        self.assertFalse(mark.passed)

    def test_delayed_shadow_enqueue_counts_against_end_to_end_wait(self) -> None:
        gh = cohort(wait=300)
        late = "2026-12-03T10:08:00+00:00"
        fj = entries(*(raw(f"a{i}", i + 1, wait=None) | {
            "enqueued_at": late, "started_at": "2026-12-03T10:09:00+00:00"} for i in range(N)))
        pairs = fpc.pair(gh, fj).pairs
        native = fpc.diagnostics(pairs)[0]
        self.assertEqual((native.github, native.forgejo), (300.0, 60.0))
        wait = fpc.marks(pairs)[0]
        self.assertEqual((wait.github, wait.forgejo), (300.0, 540.0))
        self.assertTrue(wait.covered)
        self.assertFalse(wait.passed)
        text, passed = fpc.report(gh, fj)
        self.assertFalse(passed, text)
        self.assertIn("not judged", text)

    def test_shadow_start_before_github_enqueue_is_unmeasured(self) -> None:
        gh = entries(raw("a1") | {"enqueued_at": "2026-12-03T10:05:00+00:00",
                                  "started_at": "2026-12-03T10:06:00+00:00"})
        fj = entries(raw("a1"))
        wait = fpc.marks(fpc.pair(gh, fj).pairs)[0]
        self.assertEqual((wait.eligible, wait.used), (1, 0))

    def test_check_time_over_limit_fails(self) -> None:
        names = {m.name: m for m in fpc.marks(fpc.pair(cohort(check=1000), cohort(check=800)).pairs)}
        mark = names["Linux check time median (s)"]
        self.assertTrue(mark.covered)
        self.assertFalse(mark.passed)

    def test_windows_ejection_on_github_does_not_count(self) -> None:
        gh = cohort(outcome="ejected", platform="windows")
        fj = cohort(outcome="ejected", platform="linux")
        mark = fpc.ejection_mark(fpc.pair(gh, fj).pairs)
        self.assertEqual((mark.github, mark.forgejo), (0.0, 1.0))
        self.assertFalse(mark.passed)

    def test_check_time_needs_linux_on_both_sides(self) -> None:
        gh = entries(raw("a1", check=None), raw("a2", check=1000))
        fj = entries(raw("a1", check=10), raw("a2", check=900))
        mark = fpc.marks(fpc.pair(gh, fj).pairs)[1]
        self.assertEqual((mark.used, mark.github, mark.forgejo), (1, 1000.0, 900.0))

    def test_no_data_fails(self) -> None:
        text, passed = fpc.report([], [])
        self.assertFalse(passed)
        self.assertIn("n/a", text)


class LoadTest(unittest.TestCase):
    def test_bad_record_names_the_line(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, "gh.jsonl")
            path.write_text(json.dumps(raw("a1")) + "\n\n" + '{"pr": 2}\n', encoding="utf-8")
            with self.assertRaisesRegex(ValueError, r"gh\.jsonl:3"):
                fpc.load(path)

    def test_duplicate_attempt_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = write(Path(tmp, "fj.jsonl"), raw("a1"), raw("a1", wait=120))
            with self.assertRaisesRegex(ValueError, "duplicate attempt 'a1'"):
                fpc.load(path)

    def test_missing_revision_identity_rejected(self) -> None:
        for key in ("head_sha", "base_sha", "attempt"):
            for bad in (None, "", "  "):
                record = raw("a1") | {key: bad}
                with self.subTest(key=key, value=bad), self.assertRaisesRegex(ValueError, key):
                    fpc.parse_entry(record)

    def test_null_revisions_cannot_satisfy_coverage(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            nulls = [raw(f"a{i}", i + 1) | {"head_sha": None, "base_sha": None} for i in range(N)]
            gh = write(Path(tmp, "gh.jsonl"), *nulls)
            fj = write(Path(tmp, "fj.jsonl"), *nulls)
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 2)

    def test_unattributed_ejection_rejected(self) -> None:
        for bad in (None, ""):
            with self.subTest(value=bad), self.assertRaisesRegex(ValueError, "failed_platform"):
                fpc.parse_entry(raw("a1", outcome="ejected", platform=bad))

    def test_bad_fields_rejected(self) -> None:
        cases = {
            "head_sha": raw("a1", head="abc123"),
            "base_sha": raw("a1", base=sha("A")),
            "failed_platform": raw("a1", outcome="ejected", platform="solaris"),
            "timezone": raw("a1") | {"enqueued_at": "2026-12-03T10:00:00"},
            "before enqueued_at": raw("a1") | {"started_at": "2026-12-03T09:59:00+00:00"},
            "finite": raw("a1", check=float("nan")),
            ">= 0": raw("a1", check=-5.0),
            "a number": raw("a1") | {"linux_check_seconds": "600"},
        }
        for reason, record in cases.items():
            with self.subTest(reason=reason), self.assertRaisesRegex(ValueError, reason):
                fpc.parse_entry(record)

    def test_negative_forgejo_duration_cannot_pass(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            gh = write(Path(tmp, "gh.jsonl"), *(raw(f"a{i}", i + 1, check=1000) for i in range(N)))
            fj = write(Path(tmp, "fj.jsonl"), *(raw(f"a{i}", i + 1, check=-1.0) for i in range(N)))
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 2)

    def test_shadow_input_refuses_non_linux_failures(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            gh = write(Path(tmp, "gh.jsonl"), *(raw(f"a{i}", i + 1, check=1000) for i in range(N)))
            fj = write(Path(tmp, "fj.jsonl"), *(raw(f"a{i}", i + 1, check=500, outcome="ejected",
                                                    platform="windows") for i in range(N)))
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 2)
            with self.assertRaisesRegex(ValueError, "failed_platform"):
                fpc.load(fj, fpc.SHADOW_PLATFORMS)
            self.assertEqual(len(fpc.load(fj)), N)

    def test_malformed_pr_rejected(self) -> None:
        for bad in (1.1, True, "1", 0, -3, None):
            with self.subTest(pr=bad), self.assertRaisesRegex(ValueError, "pr must be"):
                fpc.parse_entry(raw("a1") | {"pr": bad})

    def test_fractional_prs_cannot_pair(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            gh = write(Path(tmp, "gh.jsonl"), *(raw(f"a{i}", check=1000) | {"pr": 1.1} for i in range(N)))
            fj = write(Path(tmp, "fj.jsonl"), *(raw(f"a{i}", check=500) | {"pr": 1.9} for i in range(N)))
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 2)

    def test_sha256_revisions_accepted(self) -> None:
        entry = fpc.parse_entry(raw("a1", head="a" * 64))
        self.assertEqual(len(entry.head_sha), 64)

    def test_unknown_outcome_rejected(self) -> None:
        with self.assertRaises(ValueError):
            fpc.parse_entry(raw("a1", outcome="lost"))

    def test_main_exit_codes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            gh = write(Path(tmp, "gh.jsonl"), *(raw(f"a{i}", i + 1, wait=600, check=1000) for i in range(N)))
            fj = write(Path(tmp, "fj.jsonl"), *(raw(f"a{i}", i + 1, wait=60, check=500) for i in range(N)))
            few = write(Path(tmp, "few.jsonl"), raw("a0", 1, wait=60, check=500))
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 0)
            self.assertEqual(fpc.main(["x", str(gh), str(few)]), 1)
            self.assertEqual(fpc.main(["x", str(gh)]), 2)
            self.assertEqual(fpc.main(["x", str(gh), str(Path(tmp, "missing"))]), 2)


def excluded(attempt: str, reason: str = "fork", pr: int = 900) -> dict[str, object]:
    """A GitHub attempt the bridge refused to copy: no start, check time or failure."""
    record = raw(attempt, pr, wait=None, outcome="excluded", check=None)
    record["reason"] = reason
    return record


class ExcludedTest(unittest.TestCase):
    def test_excluded_needs_a_known_reason(self) -> None:
        self.assertEqual(fpc.parse_entry(excluded("e1", "author")).reason, "author")
        for bad in ("", "other", None):
            with self.subTest(reason=bad), self.assertRaises(ValueError):
                fpc.parse_entry({**excluded("e1"), "reason": bad})

    def test_excluded_carries_no_measurements(self) -> None:
        for key, value in (("started_at", "2026-12-03T10:01:00+00:00"), ("linux_check_seconds", 5.0),
                           ("failed_platform", "linux")):
            with self.subTest(key=key), self.assertRaises(ValueError):
                fpc.parse_entry({**excluded("e1"), key: value})

    def test_reason_only_valid_on_excluded(self) -> None:
        with self.assertRaises(ValueError):
            fpc.parse_entry({**raw("a1"), "reason": "fork"})

    def test_forgejo_file_refuses_excluded(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = write(Path(tmp, "fj.jsonl"), excluded("e1"))
            self.assertEqual(len(fpc.load(path)), 1)
            with self.assertRaisesRegex(ValueError, "only valid in the GitHub file"):
                fpc.load(path, fpc.SHADOW_PLATFORMS, allow_excluded=False)

    def test_excluded_makes_no_pair_and_is_not_github_only(self) -> None:
        result = fpc.pair(entries(raw("a1"), excluded("e1", "fork"), excluded("e2", "fork"), excluded("e3", "author")),
                          entries(raw("a1")))
        self.assertEqual(len(result.pairs), 1)
        self.assertEqual((result.github_only, result.forgejo_only), (0, 0))
        self.assertEqual(result.excluded, {"fork": 2, "author": 1})

    def test_excluded_attempt_that_ran_on_forgejo_is_an_error(self) -> None:
        with self.assertRaisesRegex(ValueError, "ran on Forgejo"):
            fpc.pair(entries(excluded("e1")), entries(raw("e1", 900)))

    def test_exclusions_count_against_coverage(self) -> None:
        pairs_gh, pairs_fj = cohort(N, wait=600, check=1000), cohort(N, wait=60, check=500)
        text, passed = fpc.report(pairs_gh, pairs_fj)
        self.assertTrue(passed, text)
        extra = entries(*(excluded(f"e{i}", "fork", 1000 + i) for i in range(N)))
        text, passed = fpc.report(pairs_gh + extra, pairs_fj)
        self.assertFalse(passed)
        self.assertIn(f"never copied (counted against coverage): {N}, fork {N}", text)
        self.assertIn("NO DATA", text)

    def test_few_exclusions_leave_a_pass_standing(self) -> None:
        gh = cohort(N + 4, wait=600, check=1000) + entries(excluded("e1", "unverifiable"))
        text, passed = fpc.report(gh, cohort(N + 4, wait=60, check=500))
        self.assertTrue(passed, text)
        self.assertIn("never copied (counted against coverage): 1, unverifiable 1", text)

    def test_excluded_does_not_dilute_ejection_context(self) -> None:
        gh = entries(raw("a1", outcome="ejected", platform="linux"), excluded("e1"), excluded("e2"))
        self.assertEqual(fpc.context(gh)["ejections per final attempt"], 1.0)

    def test_main_reports_excluded_in_github_file_and_rejects_it_in_forgejo(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            gh = write(Path(tmp, "gh.jsonl"), raw("a1", 1), excluded("e1"))
            fj = write(Path(tmp, "fj.jsonl"), raw("a1", 1))
            bad = write(Path(tmp, "bad.jsonl"), raw("a1", 1), excluded("e1"))
            self.assertEqual(fpc.main(["x", str(gh), str(fj)]), 1)  # too few pairs: no data, not an input error
            self.assertEqual(fpc.main(["x", str(gh), str(bad)]), 2)


if __name__ == "__main__":
    unittest.main()
