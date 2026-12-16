#!/usr/bin/python3 -I
"""#1236 slice 2: write the dedup stage-1 holdout suite with a local model.

The author model (gpt-oss-120b, D264) writes the four holdout scripts from
INTENT.md alone. A second local model (Qwen, D261) reviews them for
implementation hints by category only, and the author rewrites what it flags.
Nobody edits a test body. If the author keeps failing (HTTP 5xx, D145), the
two models swap roles.

Run on BaileyAi as the user that owns OUT:
  LLAMA_SWAP=<host>:<port> python3 -I holdout_gen.py \
      --intent /srv/lel/dedup-manager/INTENT.md \
      --out /srv/lel/dedup-manager-holdout --log /srv/lel/holdout-gen-log

Repair one file after a run found a defect in it (#1807), keeping the other
three byte-identical:
  LLAMA_SWAP=<host>:<port> python3 -I holdout_gen.py \
      --intent /srv/lel/dedup-manager/INTENT.md --from /srv/lel/dedup-manager-holdout \
      --repair safety.py --defect "crashes when the app reports no duplicate groups" \
      --out /srv/lel/dedup-manager-holdout.v2 --log /srv/lel/holdout-gen-log
The defect is one plain line naming the behaviour, never test code (D261).

Stdout shows only file names, sizes, hashes, round numbers and flag counts,
never test text (D261): whoever reads it can't learn the tests. The model
replies are kept under --log (mode 0700), on the host only.
Exit 0 when a clean suite is written, 1 otherwise.
"""
import argparse
import ast
import hashlib
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
FILES = ("match.py", "image.py", "safety.py", "resume.py")
CATEGORIES = ("internal-structure", "prescribes-method", "beyond-contract", "one-design", "other-hint")
MAX_FILE_BYTES = 64 * 1024
STDLIB = frozenset(sys.stdlib_module_names)
FILE_RE = re.compile(r"^=== FILE: (\S+) ===\n(.*?)\n=== END FILE ===$", re.M | re.S)


@dataclass(frozen=True)
class Models:
    author: str
    reviewer: str

    def swapped(self) -> "Models":
        return Models(author=self.reviewer, reviewer=self.author)


class ModelDown(Exception):
    """The model kept failing at the transport level."""


# ------------------------------------------------------------------ pure


def parse_files(reply: str) -> dict[str, str]:
    """The files in an author reply, by name. Later duplicates win."""
    return {m.group(1): m.group(2) + "\n" for m in FILE_RE.finditer(reply)}


def problems(files: dict[str, str]) -> list[str]:
    """Why a parsed suite can't be used; empty when it can. Never quotes code."""
    out = []
    missing = [f for f in FILES if f not in files]
    extra = sorted(set(files) - set(FILES))
    if missing:
        out.append(f"missing files: {', '.join(missing)}")
    if extra:
        out.append(f"unexpected files: {', '.join(extra)}")
    for name in FILES:
        if name in files:
            out += [f"{name}: {p}" for p in file_problems(files[name])]
    return out


def file_problems(text: str) -> list[str]:
    if len(text.encode()) > MAX_FILE_BYTES:
        return [f"over {MAX_FILE_BYTES} bytes"]
    try:
        tree = ast.parse(text)
    except SyntaxError as e:
        return [f"syntax error at line {e.lineno}"]
    out = [f"imports non-stdlib module {m}" for m in sorted(imported(tree) - STDLIB)]
    if "seam/run" not in text:
        out.append("never calls seam/run")
    return out


def imported(tree: ast.AST) -> set[str]:
    names = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            names |= {a.name.split(".")[0] for a in node.names}
        elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:
            names.add(node.module.split(".")[0])
    return names


def parse_flags(reply: str) -> list[tuple[str, str]] | None:
    """(file, category) flags from a review reply; None when it is malformed."""
    lines = [l.strip() for l in reply.strip().splitlines() if l.strip()]
    if lines == ["CLEAN"]:
        return []
    flags = []
    for line in lines:
        parts = line.split()
        if len(parts) != 3 or parts[0] != "FLAG" or parts[1] not in FILES or parts[2] not in CATEGORIES:
            return None
        flags.append((parts[1], parts[2]))
    return flags or None


def feedback(flags: list[tuple[str, str]], previous: dict[str, str]) -> str:
    """The author's next-round note: its own last files and the flagged categories."""
    if not flags:
        return ""
    by_file: dict[str, list[str]] = {}
    for f, c in flags:
        by_file.setdefault(f, []).append(c)
    notes = "\n".join(f"- {f}: {', '.join(sorted(set(c)))}" for f, c in sorted(by_file.items()))
    last = "".join(f"=== FILE: {f} ===\n{previous[f].rstrip(chr(10))}\n=== END FILE ===\n" for f in FILES)
    return (
        "# Your previous suite\n\n" + last + "\n# Review\n\nA reviewer flagged these files, by category "
        "(see the categories: internal-structure, prescribes-method, beyond-contract, one-design, "
        "other-hint):\n" + notes + "\n\nRewrite the flagged files so the flags no longer apply. "
        "Return all four files; keep unflagged files unchanged."
    )


def repair_feedback(target: str, defect: str, previous: dict[str, str], flags: list[tuple[str, str]]) -> str:
    """The author's note in repair mode: the current suite, the run defect and any review flags on the target."""
    last = "".join(f"=== FILE: {f} ===\n{previous[f].rstrip(chr(10))}\n=== END FILE ===\n" for f in FILES)
    cats = sorted({c for f, c in flags if f == target})
    review = f"\nA reviewer also flagged {target} for: {', '.join(cats)}.\n" if cats else ""
    return (
        "# Your previous suite\n\n" + last + "\n# Defect found in a run\n\n"
        f"- {target}: {defect}\n" + review + f"\nRewrite {target} so the defect no longer happens, "
        "within the rules above. Return all four files; the other three are kept exactly as they are."
    )


def keep_others(new: dict[str, str], old: dict[str, str], target: str) -> dict[str, str]:
    """The old suite with only `target` taken from `new`; `target` is missing if `new` lacks it."""
    out = {f: old[f] for f in FILES if f != target}
    if target in new:
        out[target] = new[target]
    return out


def render(template: str, **fields: str) -> str:
    for k, v in fields.items():
        template = template.replace("{" + k + "}", v)
    return template


def profile_set(read_roots: list[str], env: list[tuple[str, str]]) -> dict:
    """The holdout ProfileSet (rusty_bbp_host profiles.rs), one profile per file."""
    return {
        "profiles": [
            {
                "name": "holdout:" + f.removesuffix(".py"),
                "program": "/bin/sh",
                "args": ["-c", f'exec python3 -I "$BBP_HOLDOUT/{f}"'],
            }
            for f in FILES
        ],
        "read_roots": ["/bin", "/usr", "/lib", "/lib64", *read_roots],
        "env": [["PATH", "/usr/bin:/bin"], *[[k, v] for k, v in env]],
        "limits": {
            "cpu_secs": 900,
            "wall_secs": 900,
            "memory_bytes": 4 << 30,
            "file_bytes": 1 << 28,
            "open_files": 256,
            "processes": 4096,
        },
        "tree": "sha256(git write-tree id)",
    }


# -------------------------------------------------------------------- io


class Log:
    def __init__(self, root: Path):
        root.mkdir(mode=0o700, parents=True, exist_ok=True)
        os.chmod(root, 0o700)
        self.path = root / f"holdout-gen-{time.strftime('%Y%m%dT%H%M%SZ', time.gmtime())}.jsonl"

    def write(self, **record: object) -> None:
        fd = os.open(self.path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
        with os.fdopen(fd, "a") as fh:
            fh.write(json.dumps(record) + "\n")


def chat(base: str, model: str, prompt: str, log: Log, role: str, tries: int = 3) -> str:
    body = {"model": model, "messages": [{"role": "user", "content": prompt}], "temperature": 0.2}
    if model.startswith("gpt-oss"):
        body["reasoning_effort"] = "high"
    data = json.dumps(body).encode()
    for attempt in range(1, tries + 1):
        req = urllib.request.Request(f"http://{base}/v1/chat/completions", data, {"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=1800) as r:
                reply = json.load(r)["choices"][0]["message"]["content"] or ""
            log.write(role=role, model=model, attempt=attempt, prompt=prompt, reply=reply)
            return reply
        except (urllib.error.URLError, TimeoutError, KeyError, IndexError, ValueError) as e:
            log.write(role=role, model=model, attempt=attempt, error=repr(e))
            print(f"{role} {model}: attempt {attempt} failed ({type(e).__name__})")
            time.sleep(10 * attempt)
    raise ModelDown(model)


def author_round(base: str, models: Models, prompt: str, log: Log, tries: int = 3, shape=lambda f: f) -> dict[str, str]:
    """A valid suite from the author, retrying with its validation problems. `shape` adjusts the parsed files."""
    note = ""
    for attempt in range(1, tries + 1):
        files = shape(parse_files(chat(base, models.author, prompt + note, log, "author")))
        issues = problems(files)
        if not issues:
            return files
        print(f"author {models.author}: attempt {attempt} unusable ({len(issues)} problems)")
        note = "\n\n# Your last reply could not be used\n\n" + "\n".join(f"- {i}" for i in issues)
    raise ModelDown(models.author)


def review(base: str, models: Models, intent: str, files: dict[str, str], log: Log) -> list[tuple[str, str]]:
    suite = "".join(f"=== FILE: {f} ===\n{files[f]}=== END FILE ===\n" for f in FILES)
    prompt = render((HERE / "holdout-review-prompt.md").read_text(), intent=intent, files=suite)
    for _ in range(3):
        flags = parse_flags(chat(base, models.reviewer, prompt, log, "reviewer"))
        if flags is not None:
            return flags
        print(f"reviewer {models.reviewer}: malformed reply, asking again")
    raise ModelDown(models.reviewer)


def generate(base: str, models: Models, intent: str, rounds: int, log: Log) -> dict[str, str] | None:
    template = (HERE / "holdout-author-prompt.md").read_text()
    files: dict[str, str] = {}
    flags: list[tuple[str, str]] = []
    for n in range(1, rounds + 1):
        prompt = render(template, intent=intent.rstrip("\n"), feedback=feedback(flags, files))
        files = author_round(base, models, prompt, log)
        flags = review(base, models, intent, files, log)
        counts = {c: sum(1 for _, x in flags if x == c) for c in CATEGORIES if any(x == c for _, x in flags)}
        print(f"round {n}: author {models.author}, reviewer {models.reviewer}, flags {json.dumps(counts)}")
        log.write(role="round", n=n, models=[models.author, models.reviewer], flags=flags)
        if not flags:
            return files
    return None


def repair(
    base: str, models: Models, intent: str, old: dict[str, str], target: str, defect: str, rounds: int, log: Log
) -> dict[str, str] | None:
    """`old` with `target` rewritten until the review flags nothing on it; None after `rounds`.

    Flags on the other files are counted but not acted on: those files passed review
    before and are not changed."""
    template = (HERE / "holdout-author-prompt.md").read_text()
    files, flags = old, []
    for n in range(1, rounds + 1):
        note = repair_feedback(target, defect, files, flags)
        prompt = render(template, intent=intent.rstrip("\n"), feedback=note)
        files = author_round(base, models, prompt, log, shape=lambda f: keep_others(f, old, target))
        all_flags = review(base, models, intent, files, log)
        flags = [x for x in all_flags if x[0] == target]
        print(f"repair round {n}: author {models.author}, flags on {target} {len(flags)}, on others {len(all_flags) - len(flags)} (ignored)")
        log.write(role="repair-round", n=n, target=target, models=[models.author, models.reviewer], flags=all_flags)
        if not flags:
            return files
    return None


@dataclass(frozen=True)
class Published:
    """A published suite as raw bytes: the four files and the profile sidecar beside its root."""

    files: dict[str, bytes]
    profiles: bytes

    def text(self) -> dict[str, str]:
        """The files decoded for the model prompts, line endings untouched."""
        return {f: b.decode("utf-8") for f, b in self.files.items()}


def sidecar(root: Path) -> Path:
    return root.parent / f"{root.name}.profiles.json"


def read_suite(root: Path) -> Published:
    """Capture a suite's bytes once, before any model call; refuse one that is incomplete or unreadable."""
    missing = [f for f in FILES if not (root / f).is_file()]
    if missing:
        raise SystemExit(f"{root} lacks {', '.join(missing)}")
    if not sidecar(root).is_file():
        raise SystemExit(f"{sidecar(root)} missing")
    got = Published({f: (root / f).read_bytes() for f in FILES}, sidecar(root).read_bytes())
    try:
        got.text()
        json.loads(got.profiles)
    except (UnicodeDecodeError, ValueError) as e:
        raise SystemExit(f"{root}: unreadable suite or profile set ({type(e).__name__})") from e
    return got


def claim_empty(out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        raise SystemExit(f"{out} is not empty; refusing to overwrite a suite")


def write_repaired(out: Path, src: Published, target: str, new: str) -> Published:
    """Publish `src` with only `target` replaced; every other byte, the sidecar included, goes through as read.

    Returns the published bytes, read back, and refuses if any kept byte changed."""
    blobs = dict(src.files)
    blobs[target] = new.encode("utf-8")
    claim_empty(out)
    for f in FILES:
        (out / f).write_bytes(blobs[f])
        os.chmod(out / f, 0o644)
    sidecar(out).write_bytes(src.profiles)
    got = Published({f: (out / f).read_bytes() for f in FILES}, sidecar(out).read_bytes())
    drift = [f for f in FILES if got.files[f] != blobs[f]] + (["profiles"] if got.profiles != src.profiles else [])
    if drift:
        raise SystemExit(f"published bytes differ from what was meant for {', '.join(drift)}")
    return got


def write_suite(out: Path, files: dict[str, str], profiles: dict) -> None:
    claim_empty(out)
    for f in FILES:
        (out / f).write_text(files[f])
        os.chmod(out / f, 0o644)
    (out.parent / f"{out.name}.profiles.json").write_text(json.dumps(profiles, indent=2) + "\n")


def report_repair(got: Published, src: Published, out: Path) -> None:
    """Sizes and digests of the published bytes, each marked unchanged when it matches the input byte for byte."""
    def line(name: str, b: bytes, was: bytes) -> str:
        same = " (unchanged)" if b == was else ""
        return f"{name} {len(b)} bytes sha256 {hashlib.sha256(b).hexdigest()}{same}"
    for f in FILES:
        print(line(f, got.files[f], src.files[f]))
    print(line(f"profiles {sidecar(out)}", got.profiles, src.profiles))


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--intent", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True, help="holdout root; must be empty or absent")
    ap.add_argument("--log", type=Path, required=True, help="host-only log dir (mode 0700)")
    ap.add_argument("--author", default="gpt-oss-120b")
    ap.add_argument("--reviewer", default="qwen3.6-35b-a3b")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--read-root", action="append", default=[], help="extra read root for the profiles (toolchain, mirror)")
    ap.add_argument("--env", action="append", default=[], help="extra KEY=VALUE for the profiles")
    ap.add_argument("--repair", choices=FILES, help="rewrite only this file of the suite in --from")
    ap.add_argument("--defect", default="", help="with --repair: one plain line on what went wrong, no code")
    ap.add_argument("--from", dest="from_", type=Path, help="with --repair: the current suite root")
    a = ap.parse_args(argv)
    if a.repair and (a.from_ is None or not a.defect.strip() or "\n" in a.defect or len(a.defect) > 300):
        print("--repair needs --from and a one-line --defect of at most 300 characters", file=sys.stderr)
        return 1
    base = os.environ.get("LLAMA_SWAP", "")
    if not base:
        print("set LLAMA_SWAP=<host>:<port>", file=sys.stderr)
        return 1
    env = [tuple(e.split("=", 1)) for e in a.env]
    if any(len(e) != 2 for e in env):
        print("--env takes KEY=VALUE", file=sys.stderr)
        return 1
    intent = a.intent.read_text()
    print(f"intent {a.intent} sha256 {hashlib.sha256(intent.encode()).hexdigest()}")
    log, models = Log(a.log), Models(a.author, a.reviewer)
    src = read_suite(a.from_) if a.repair else None  # captured once, before any model call
    old = src.text() if src else {}

    def run(m: Models) -> dict[str, str] | None:
        if a.repair:
            return repair(base, m, intent, old, a.repair, a.defect.strip(), a.rounds, log)
        return generate(base, m, intent, a.rounds, log)

    try:
        files = run(models)
    except ModelDown as e:
        print(f"{e} kept failing; swapping author and reviewer (D264)")
        try:
            files = run(models.swapped())
        except ModelDown as e2:
            print(f"{e2} kept failing too; no suite written")
            return 1
    if files is None:
        print(f"still flagged after {a.rounds} rounds; no suite written. Log: {log.path}")
        return 1
    if src:
        report_repair(write_repaired(a.out, src, a.repair, files[a.repair]), src, a.out)
        print(f"log {log.path}")
        return 0
    write_suite(a.out, files, profile_set(a.read_root, env))
    for f in FILES:
        b = files[f].encode()
        same = " (unchanged)" if old.get(f) == files[f] else ""
        print(f"{f} {len(b)} bytes sha256 {hashlib.sha256(b).hexdigest()}{same}")
    print(f"profiles {a.out.parent / (a.out.name + '.profiles.json')}; log {log.path}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
