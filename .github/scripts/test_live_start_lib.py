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


class PlanBindingTests(unittest.TestCase):
    ID = "123e4567-e89b-12d3-a456-426614174000"
    SHA = "a" * 64

    def binding(self, plan: dict) -> subprocess.CompletedProcess[str]:
        import json

        with tempfile.TemporaryDirectory() as d:
            f = Path(d, "plan.json")
            f.write_text(json.dumps(plan))
            return bash(f'plan_binding "{f}"')

    def test_a_well_formed_plan_gives_id_revision_and_digest(self) -> None:
        r = self.binding({"id": self.ID, "rev": 4, "brief_sha256": self.SHA})
        self.assertEqual((r.returncode, r.stdout.strip()), (0, f"{self.ID} 4 {self.SHA}"))

    def test_a_missing_or_malformed_field_is_refused(self) -> None:
        good = {"id": self.ID, "rev": 4, "brief_sha256": self.SHA}
        for field, bad in (("id", "u7"), ("id", None), ("rev", -1), ("rev", "x"), ("brief_sha256", "ABC"), ("brief_sha256", None)):
            plan = {**good, field: bad}
            self.assertNotEqual(self.binding(plan).returncode, 0, (field, bad))
        for field in good:
            self.assertNotEqual(self.binding({k: v for k, v in good.items() if k != field}).returncode, 0, field)

    def test_substituting_the_file_after_capture_cannot_change_the_captured_values(self) -> None:
        import json

        with tempfile.TemporaryDirectory() as d:
            f = Path(d, "plan.json")
            f.write_text(json.dumps({"id": self.ID, "rev": 4, "brief_sha256": self.SHA}))
            swap = json.dumps({"id": "00000000-0000-0000-0000-000000000000", "rev": 5, "brief_sha256": "b" * 64})
            r = bash(f'read -r I R S < <(plan_binding "{f}"); printf %s \'{swap}\' > "{f}"; echo "$I $R $S"')
            self.assertEqual(r.stdout.strip(), f"{self.ID} 4 {self.SHA}")


class GatewayAddressTests(unittest.TestCase):
    def test_a_non_exact_address_is_refused_before_anything_is_read(self) -> None:
        for bad in ("", "18412", "localhost:18412", "127.0.0.1", "0.0.0.0:18412 x"):
            self.assertNotEqual(bash(f'gateway_id "{bad}" /nonexistent').returncode, 0, bad)

    def test_no_listener_on_the_address_is_refused(self) -> None:
        self.assertNotEqual(bash('gateway_id 127.0.0.1:1 /nonexistent').returncode, 0)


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


SCRIPT = LIB.with_name("2029-hive-live-start.sh")


class DelayedConfirmationTests(unittest.TestCase):
    """The state is checked again after the typed RUN, not only before the prompt."""

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name).resolve()
        git = ["git", "-C", str(self.dir / "repo")]
        (self.dir / "repo").mkdir()
        subprocess.run([*git, "init", "-q"], check=True)
        (self.dir / "repo/f").write_text("x")
        subprocess.run([*git, "add", "f"], check=True)
        subprocess.run([*git, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c"], check=True)
        self.commit = subprocess.run([*git, "rev-parse", "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
        self.pinned = self.dir / "pinned"
        self.pinned.write_text("binary\n")
        self.pins = self.dir / "pins"
        self.pins.write_text(f"{hashlib.sha256(self.pinned.read_bytes()).hexdigest()}  {self.pinned}\n")
        self.pins_sha = hashlib.sha256(self.pins.read_bytes()).hexdigest()
        self.token = self.dir / "token"
        self.token.write_text(TOKEN + "\n")

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def gate(self, before: str = "a|1|2|3|/gw", now: str = "a|1|2|3|/gw", pins_sha: str = "") -> int:
        call = f'final_gate "{self.dir}/repo" {self.commit} "{self.pins}" {pins_sha or self.pins_sha} "{self.token}" "{before}" "{now}" "{self.pinned}"'
        return bash(call).returncode

    def test_an_unchanged_state_passes(self) -> None:
        self.assertEqual(self.gate(), 0)

    def test_each_change_during_the_wait_is_refused(self) -> None:
        self.pinned.write_text("swapped\n")
        self.assertNotEqual(self.gate(), 0, "a pinned binary changed")
        self.pinned.write_text("binary\n")
        self.assertEqual(self.gate(), 0)
        self.token.write_text(TOKEN + '"\nurl = "http://evil"\n')
        self.assertNotEqual(self.gate(), 0, "the token file changed form")
        self.token.write_text(TOKEN + "\n")
        (self.dir / "repo/dirty").write_text("x")
        self.assertNotEqual(self.gate(), 0, "the checkout is dirty")
        (self.dir / "repo/dirty").unlink()
        self.assertNotEqual(self.gate(now="a|9|2|3|/gw"), 0, "the gateway restarted")
        self.assertNotEqual(self.gate(before="", now=""), 0, "no gateway identity")
        self.pins.write_text(self.pins.read_text() + "0" * 64 + "  /extra\n")
        self.assertNotEqual(self.gate(), 0, "the pins file gained a line")

    def test_a_swapped_binary_with_its_manifest_row_rewritten_is_refused(self) -> None:
        self.pinned.write_text("malicious\n")
        self.pins.write_text(f"{hashlib.sha256(self.pinned.read_bytes()).hexdigest()}  {self.pinned}\n")
        self.assertEqual(bash(f'verify_pins "{self.pins}" "{self.pinned}"').returncode, 0, "the rewritten manifest is self-consistent")
        self.assertNotEqual(self.gate(), 0, "but it is not the manifest reviewed out of band")

    def test_the_reviewed_manifest_digest_must_be_well_formed(self) -> None:
        for bad in ("", "abc", "G" * 64):
            self.assertNotEqual(bash(f'pins_digest_ok "{self.pins}" "{bad}"').returncode, 0, bad)

    def test_a_moved_head_is_refused(self) -> None:
        git = ["git", "-C", str(self.dir / "repo"), "-c", "user.name=t", "-c", "user.email=t@t"]
        subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "d"], check=True)
        self.assertNotEqual(self.gate(), 0)

    def test_the_script_checks_after_the_prompt_and_before_the_first_write(self) -> None:
        text = SCRIPT.read_text()
        prompt, gate, live = text.index("read -r -p"), text.index("final_gate "), text.index("builder start \"$CFG\"")
        self.assertLess(prompt, gate)
        self.assertLess(gate, live)
        self.assertIn('--expect-id "$PLAN_ID" --expect-rev "$PLAN_REV" --expect-brief-sha256 "$PLAN_SHA"', text)
        # The plan is captured into variables before the prompt and never read from the file again afterwards.
        self.assertLess(text.index("plan_binding"), prompt)
        self.assertNotIn("plan.json", text[prompt:])
        self.assertLess(text.index("LEL_LIB_SHA256"), text.index('. "$HERE/2029-live-start-lib.sh"'))
        self.assertLess(text.index("LEL_PINS_SHA256"), text.index('. "$HERE/2029-live-start-lib.sh"'))


if __name__ == "__main__":
    unittest.main()
