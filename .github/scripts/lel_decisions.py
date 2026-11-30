#!/usr/bin/env python3
"""Let Em Loose decision numbers: pending ids in PRs, numbers assigned at merge.

A PR writes a new entry as ``D~<key>`` (the entry's ``lel:<card>:<slug>`` key)
in both its index row and its ``## `` heading, and refers to it as ``D~<key>``.
``stamp`` swaps every ``D~<key>`` for the next free ``D<n>`` (after the highest
number on origin/main or in the file) just before the PR is queued; ``check``
fails on duplicate or unmatched ids and on orphan pending references, with
``--final`` on any pending id, and with ``--base REF`` on a number that is not
above REF's highest (a stale stamp).

Reference scope, shared by both commands: every ``*.md`` under
``docs/projects/let-em-loose/``. A pending reference is ``D~lel:<card>:<slug>``
only; placeholders such as ``D~<key>`` in syntax examples never match it, so
examples are excluded by that one rule. ``stamp`` rewrites the other files
first and the log last, atomically per file, so an interrupted run leaves the
index pending and a rerun against the same base finishes with the same numbers.
Stamp after refreshing main; reviewers queue one number-allocating PR at a
time and run ``check --final --base origin/main`` on the pushed stamped head.
"""
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

LOG = Path("docs/projects/let-em-loose/DECISIONS.md")
ID = r"D(?:\d+|~lel:[a-z0-9_-]+:[a-z0-9_-]+(?:\.[a-z0-9_-]+)*)"
ROW = re.compile(rf"^\| ({ID}) \|", re.M)
HEAD = re.compile(rf"^## ({ID})\. ", re.M)
PENDING = re.compile(r"D~lel:[a-z0-9_-]+:[a-z0-9_-]+(?:\.[a-z0-9_-]+)*")


def numbers(text: str) -> list[int]:
    return [int(m[1:]) for m in ROW.findall(text) if m[1:].isdigit()]


def scope(root: Path = Path(".")) -> list[Path]:
    """The reference scope: the log and every other markdown file beside it."""
    return sorted((root / LOG.parent).rglob("*.md"))


def check(text: str, final: bool, others: dict[str, str] | None = None,
          base: str | None = None) -> list[str]:
    """Problems in the log `text`; `others` maps the other scope files to their text."""
    errors: list[str] = []
    rows, heads = ROW.findall(text), HEAD.findall(text)
    for kind, ids in (("index row", rows), ("heading", heads)):
        errors += [f"duplicate {kind} {i}" for i in sorted(set(ids)) if ids.count(i) > 1]
    errors += [f"{i} has no heading" for i in rows if i not in heads]
    errors += [f"{i} has no index row" for i in heads if i not in rows]
    refs = {"DECISIONS.md": PENDING.findall(text), **{n: PENDING.findall(s) for n, s in (others or {}).items()}}
    for name, found in refs.items():
        errors += [f"{name}: {r} has no index row" for r in dict.fromkeys(found) if r not in rows]
        if final:
            errors += [f"{name}: {r} is still pending: run stamp" for r in dict.fromkeys(found)]
    if final:
        errors += [f"{i} is still pending: run stamp" for i in dict.fromkeys(rows) if "~" in i]
    if base is not None:
        old = set(ROW.findall(base))
        top = max(numbers(base), default=0)
        errors += [f"{i} is new but not above main's D{top}: re-run stamp"
                   for i in dict.fromkeys(rows) if i not in old and i[1:].isdigit() and int(i[1:]) <= top]
    return errors


def stamp(text: str, base: str) -> dict[str, str]:
    """Map each pending index-row id to the next free number, in row order."""
    nxt = max(numbers(base) + numbers(text), default=0) + 1
    pending = list(dict.fromkeys(i for i in ROW.findall(text) if "~" in i))
    return {p: f"D{nxt + n}" for n, p in enumerate(pending)}


def apply(text: str, mapping: dict[str, str]) -> str:
    return PENDING.sub(lambda m: mapping.get(m[0], m[0]), text)


def write_atomic(path: Path, text: str) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(text, encoding="utf-8")
    os.replace(tmp, path)


def stamp_tree(root: Path, base: str) -> dict[str, str]:
    """Stamp the scope under `root`: other files first, the log last."""
    log = root / LOG
    mapping = stamp(log.read_text(encoding="utf-8"), base)
    if not mapping:
        return mapping
    for path in [p for p in scope(root) if p != log] + [log]:
        old = path.read_text(encoding="utf-8")
        if PENDING.search(old):
            write_atomic(path, apply(old, mapping))
    return mapping


def base_text(ref: str) -> str:
    out = subprocess.run(["git", "show", f"{ref}:{LOG}"], capture_output=True, text=True)
    if out.returncode:
        sys.exit(f"cannot read {LOG} from {ref}: {out.stderr.strip()}")
    return out.stdout


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("cmd", choices=["check", "stamp"])
    ap.add_argument("--final", action="store_true", help="check: reject pending ids (merge queue)")
    ap.add_argument("--base", help="check: new numbers must exceed this ref's; stamp: ref holding the log (default origin/main)")
    args = ap.parse_args(argv)
    root = Path(".")
    if args.cmd == "check":
        others = {str(p.relative_to(root / LOG.parent)): p.read_text(encoding="utf-8")
                  for p in scope(root) if p != root / LOG}
        base = base_text(args.base) if args.base else None
        errors = check((root / LOG).read_text(encoding="utf-8"), args.final, others, base)
        print("\n".join(errors) or "decision log ok")
        return 1 if errors else 0
    mapping = stamp_tree(root, base_text(args.base or "origin/main"))
    print("\n".join(f"{p} -> {n}" for p, n in mapping.items()) or "nothing pending")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
