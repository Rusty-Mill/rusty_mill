"""Tests for check_dalek_lock.py against synthetic Cargo.lock fixtures (no resolving)."""
from __future__ import annotations

import contextlib
import io
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import check_dalek_lock  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
CRATES_IO = check_dalek_lock.CRATES_IO
APPROVED = check_dalek_lock.APPROVED


def lock(*entries: tuple[str, str, str]) -> str:
    """A minimal Cargo.lock with one package per (name, version, source)."""
    body = "".join(
        f'\n[[package]]\nname = "{name}"\nversion = "{version}"\nsource = "{source}"\n'
        for name, version, source in entries
    )
    return "version = 4\n" + body


def dalek(version: str, source: str = CRATES_IO) -> tuple[str, str, str]:
    return ("curve25519-dalek", version, source)


class GuardTests(unittest.TestCase):
    def assert_allowed(self, *entries: tuple[str, str, str]) -> None:
        self.assertEqual(check_dalek_lock.problems(lock(*entries)), [])

    def assert_rejected(self, version: str, expected: str, source: str = CRATES_IO) -> None:
        found = check_dalek_lock.problems(lock(dalek(APPROVED), dalek(version, source)))
        self.assertEqual(len(found), 1, found)
        self.assertIn("RUSTSEC-2026-0620", found[0])
        self.assertIn(expected, found[0])

    def test_the_approved_copy_and_fixed_releases_pass(self) -> None:
        self.assert_allowed(dalek("4.1.3"), dalek("5.1.0"), dalek("5.2.0"), dalek("6.0.0"))

    def test_no_dalek_at_all_passes(self) -> None:
        self.assert_allowed(("other", "1.0.0", CRATES_IO))

    def test_stable_affected_versions_fail(self) -> None:
        for version in ("4.1.2", "4.0.0", "3.2.1", "1.1.0", "5.0.0"):
            with self.subTest(version=version):
                self.assert_rejected(version, "is affected")

    def test_prereleases_fail_even_past_the_fix(self) -> None:
        for version in ("5.0.0-pre.1", "5.0.0-rc.0", "4.1.3-pre.0", "5.1.0-rc.1", "5.2.0-pre.0"):
            with self.subTest(version=version):
                self.assert_rejected(version, "prerelease")

    def test_build_metadata_fails(self) -> None:
        self.assert_rejected("5.1.0+local", "build metadata")

    def test_non_crates_io_sources_fail(self) -> None:
        git = "git+https://github.com/dalek-cryptography/curve25519-dalek?rev=abc#abc"
        self.assert_rejected("4.1.3", "not from crates.io", source=git)

    def test_the_repository_lockfile_passes(self) -> None:
        text = (REPO / "Cargo.lock").read_text(encoding="utf-8")
        self.assertEqual(check_dalek_lock.problems(text), [])

    def test_main_exits_non_zero_on_a_bad_lock(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "Cargo.lock"
            path.write_text(lock(dalek("5.0.0-pre.1")), encoding="utf-8")
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(check_dalek_lock.main(["check", str(path)]), 1)


class WorkflowTests(unittest.TestCase):
    def test_the_cargo_deny_job_guards_the_committed_lock_first(self) -> None:
        ci = (REPO / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
        job = re.search(r"^  cargo-deny:\n(.*?)(?=^  \S)", ci, re.MULTILINE | re.DOTALL)
        self.assertIsNotNone(job, "ci.yml has no cargo-deny job")
        runs = re.findall(r"^      - run: (.+)$", job.group(1), re.MULTILINE)
        guard = "python3 .github/scripts/check_dalek_lock.py Cargo.lock"
        self.assertIn(guard, runs)
        deny = [run for run in runs if run.startswith("cargo deny")]
        self.assertTrue(deny, "the job runs no cargo deny")
        for run in deny:
            self.assertIn("--locked", run.split(), run)
        cargo = [i for i, run in enumerate(runs) if run.startswith("cargo")]
        self.assertLess(runs.index(guard), min(cargo), "guard must read the lock before cargo runs")


if __name__ == "__main__":
    unittest.main()
