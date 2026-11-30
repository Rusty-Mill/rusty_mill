#!/usr/bin/env python3
"""Let Em Loose decision numbers: pending ids in PRs, numbers assigned at merge.

A PR writes a new entry as ``D~<key>`` (the entry's ``lel:<card>:<slug>`` key)
in both its index row and its ``## `` heading, and refers to it as ``D~<key>``.
``stamp`` swaps every ``D~<key>`` for the next free ``D<n>`` (after the highest
number on origin/main or in the file) just before the PR is queued; ``check``
fails on duplicate or unmatched ids, and with ``--final`` on any pending id.
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

LOG = Path("docs/projects/let-em-loose/DECISIONS.md")
ID = r"D(?:\d+|~[a-z0-9:_-]+(?:\.[a-z0-9:_-]+)*)"
ROW = re.compile(rf"^\| ({ID}) \|", re.M)
HEAD = re.compile(rf"^## ({ID})\. ", re.M)
PENDING = re.compile(r"D~[a-z0-9:_-]+(?:\.[a-z0-9:_-]+)*")


def numbers(text: str) -> list[int]:
    return [int(m[1:]) for m in ROW.findall(text) if m[1:].isdigit()]


def check(text: str, final: bool) -> list[str]:
    errors: list[str] = []
    rows, heads = ROW.findall(text), HEAD.findall(text)
    for kind, ids in (("index row", rows), ("heading", heads)):
        errors += [f"duplicate {kind} {i}" for i in sorted(set(ids)) if ids.count(i) > 1]
    errors += [f"{i} has no heading" for i in rows if i not in heads]
    errors += [f"{i} has no index row" for i in heads if i not in rows]
    if final:
        errors += [f"{i} is still pending: run stamp" for i in dict.fromkeys(rows) if "~" in i]
    return errors


def stamp(text: str, base: str) -> tuple[dict[str, str], str]:
    """Return the pending-to-number map and `text` with it applied."""
    nxt = max(numbers(base) + numbers(text), default=0) + 1
    pending = list(dict.fromkeys(i for i in ROW.findall(text) if "~" in i))
    mapping = {p: f"D{nxt + n}" for n, p in enumerate(pending)}
    return mapping, apply(text, mapping)


def apply(text: str, mapping: dict[str, str]) -> str:
    return PENDING.sub(lambda m: mapping.get(m[0], m[0]), text)


def base_text(ref: str) -> str:
    out = subprocess.run(["git", "show", f"{ref}:{LOG}"], capture_output=True, text=True)
    if out.returncode:
        sys.exit(f"cannot read {LOG} from {ref}: {out.stderr.strip()}")
    return out.stdout


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("cmd", choices=["check", "stamp"])
    ap.add_argument("--final", action="store_true", help="check: reject pending ids (merge queue)")
    ap.add_argument("--base", default="origin/main", help="stamp: ref holding the current log")
    args = ap.parse_args(argv)
    text = LOG.read_text(encoding="utf-8")
    if args.cmd == "check":
        errors = check(text, args.final)
        print("\n".join(errors) or "decision log ok")
        return 1 if errors else 0
    mapping, stamped = stamp(text, base_text(args.base))
    if not mapping:
        print("nothing pending")
        return 0
    LOG.write_text(stamped, encoding="utf-8")
    for path in LOG.parent.rglob("*.md"):
        if path != LOG and PENDING.search(old := path.read_text(encoding="utf-8")):
            path.write_text(apply(old, mapping), encoding="utf-8")
    print("\n".join(f"{p} -> {n}" for p, n in mapping.items()))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
