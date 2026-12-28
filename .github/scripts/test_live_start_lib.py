"""Tests for docs/projects/let-em-loose/2029-live-start-lib.sh: fake files only, no Hive, board or model."""
from __future__ import annotations

import hashlib
import subprocess
import tempfile
import unittest
from pathlib import Path

LIB = Path(__file__).resolve().parents[2] / "docs/projects/let-em-loose/2029-live-start-lib.sh"
TOKEN = "TOKEN-abcdefghijklmnop0123"


def bash(call: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(["bash", "-c", f'. "{LIB}"; {call}'], capture_output=True, text=True, check=False)


class UrlTests(unittest.TestCase):
    def test_only_a_bare_loopback_host_and_port_pass(self) -> None:
        for url in ("http://127.0.0.1:8080", "http://localhost:1", "http://[::1]:65535"):
            self.assertEqual(bash(f'loopback_url "{url}"').returncode, 0, url)

    def test_everything_else_is_refused(self) -> None:
        bad = ("http://board.example:80", "http://10.0.0.5:80", "https://127.0.0.1:8080", "http://127.0.0.1",
               "http://127.0.0.1:8080/", "http://127.0.0.1:8080/x", "http://u:p@127.0.0.1:8080",
               "http://127.0.0.1:0", "http://127.0.0.1:70000", "http://127.0.0.1.evil.example:80", "http://127.0.0.1:80@evil", "")
        for url in bad:
            self.assertNotEqual(bash(f'loopback_url "{url}"').returncode, 0, url)


class TokenTests(unittest.TestCase):
    def check(self, content: str) -> int:
        with tempfile.TemporaryDirectory() as d:
            f = Path(d, "t")
            f.write_bytes(content.encode())
            return bash(f'token_ok "{f}"').returncode

    def test_one_canonical_line_passes(self) -> None:
        self.assertEqual(self.check(TOKEN + "\n"), 0)
        self.assertEqual(self.check(TOKEN), 0)

    def test_anything_that_could_inject_curl_config_fails(self) -> None:
        for bad in (TOKEN + '"\nurl = "http://evil"\n', TOKEN + "\nsecond\n", 'a" b' + TOKEN, "short", "", TOKEN + " x", "\n"):
            self.assertNotEqual(self.check(bad), 0, repr(bad))

    def test_a_missing_file_fails_without_printing_a_token(self) -> None:
        r = bash('token_ok /nonexistent')
        self.assertNotEqual(r.returncode, 0)
        self.assertNotIn(TOKEN, r.stdout + r.stderr)


class PinTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name).resolve()
        self.files = []
        for n in ("a", "b"):
            f = self.dir / n
            f.write_text(f"content {n}\n")
            self.files.append(f)
        self.pins = self.dir / "pins"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def line(self, f: Path, path: str | None = None, digest: str | None = None) -> str:
        return f"{digest or hashlib.sha256(f.read_bytes()).hexdigest()}  {path or f}\n"

    def run_verify(self, manifest: str, files: list[Path] | None = None) -> subprocess.CompletedProcess[str]:
        self.pins.write_text(manifest)
        args = " ".join(f'"{f}"' for f in (files or self.files))
        return bash(f'verify_pins "{self.pins}" {args}')

    def good(self) -> str:
        return "".join(self.line(f) for f in self.files)

    def test_an_exact_manifest_passes(self) -> None:
        self.assertEqual(self.run_verify(self.good()).returncode, 0)

    def test_hash_drift_fails(self) -> None:
        manifest = self.good()
        self.files[0].write_text("changed\n")
        self.assertNotEqual(self.run_verify(manifest).returncode, 0)

    def test_a_missing_line_fails(self) -> None:
        self.assertNotEqual(self.run_verify(self.line(self.files[0])).returncode, 0)

    def test_a_duplicate_line_fails(self) -> None:
        self.assertNotEqual(self.run_verify(self.good() + self.line(self.files[0])).returncode, 0)

    def test_an_extra_unrequired_line_fails(self) -> None:
        other = self.dir / "other"
        other.write_text("x")
        self.assertNotEqual(self.run_verify(self.good() + self.line(other)).returncode, 0)

    def test_a_misleading_filename_containing_the_path_does_not_count(self) -> None:
        decoy = self.dir / "a.bak"
        decoy.write_text("decoy")
        manifest = self.line(decoy) + self.line(self.files[1])
        self.assertNotEqual(self.run_verify(manifest).returncode, 0)

    def test_a_path_that_only_contains_the_required_path_does_not_count(self) -> None:
        manifest = self.line(self.files[0], path=f"{self.files[0]}x") + self.line(self.files[1])
        self.assertNotEqual(self.run_verify(manifest).returncode, 0)

    def test_malformed_lines_fail(self) -> None:
        for extra in ("garbage\n", "ABC  /x\n", "\n"):
            self.assertNotEqual(self.run_verify(self.good() + extra).returncode, 0, repr(extra))

    def test_a_symlink_or_directory_is_not_a_required_file(self) -> None:
        link = self.dir / "link"
        link.symlink_to(self.files[0])
        self.assertNotEqual(self.run_verify(self.line(link), [link]).returncode, 0)
        self.assertNotEqual(self.run_verify("", [self.dir]).returncode, 0)

    def test_a_missing_manifest_fails(self) -> None:
        self.assertNotEqual(bash(f'verify_pins "{self.dir}/none" "{self.files[0]}"').returncode, 0)


if __name__ == "__main__":
    unittest.main()
