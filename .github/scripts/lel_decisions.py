#!/usr/bin/env python3
"""Let Em Loose decision numbers: pending ids in PRs, numbers assigned at merge.

A PR writes a new entry as ``D~<key>`` (the entry's ``lel:<card>:<slug>`` key)
in both its index row and its ``## `` heading, and refers to it as ``D~<key>``.
``stamp`` swaps every ``D~<key>`` for the next free ``D<n>`` (after the highest
number on origin/main or in the file) just before the PR is queued. Numbers above
1000 are not stamp's: they come from remind-me's global log (``decision_ref:
"next"``, AGENTS.md "Decisions and questions"), are written as returned, and are
ignored by the numbering, the stale-stamp check and unstamp; ``check``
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
``check --base`` also rejects a number whose ``**Key.**`` differs from the one
it has in REF (another decision took it); amendments keep the key and pass.

Recovery. ``stamp`` first writes ``.stamp-in-progress.json`` (its mapping) and
removes it when the log is written. If it stops midway: rerun it against the
same base (it resumes), or run ``unstamp`` to restore the pending references,
then refresh main and ``stamp`` again; it refuses to start over from a changed
base. After a finished stamp that main has overtaken, run ``unstamp`` *before*
merging main (it reverses the numbers new since the merge-base), merge main,
then ``stamp``.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

LOG = Path("docs/projects/let-em-loose/DECISIONS.md")
ID = r"D(?:\d+|~lel:[a-z0-9_-]+:[a-z0-9_-]+(?:\.[a-z0-9_-]+)*)"
ROW = re.compile(rf"^\| ({ID}) \|", re.M)
HEAD = re.compile(rf"^## ({ID})\. ", re.M)
NUMBER_TOKEN = re.compile(r"\bD\d+\b")
KEY = re.compile(r"^\*\*Key\.\*\* `?(\S+?)`?\s*$", re.M)
MARK = LOG.parent / ".stamp-in-progress.json"
PENDING = re.compile(r"D~lel:[a-z0-9_-]+:[a-z0-9_-]+(?:\.[a-z0-9_-]+)*")
LEGACY_MAX = 1000  # D1001 and up come from remind-me's global log, never from stamp


def legacy(i: str) -> bool:
    """True for a local number that stamp assigns (D1..D1000), not a global one."""
    return i[1:].isdigit() and int(i[1:]) <= LEGACY_MAX


def numbers(text: str) -> list[int]:
    return [int(m[1:]) for m in ROW.findall(text) if legacy(m)]


def keys(text: str) -> dict[str, str]:
    """Entry id -> its ``**Key.**`` line, for the entries that have one."""
    spans = list(HEAD.finditer(text))
    ends = [m.start() for m in spans[1:]] + [len(text)]
    found = {m[1]: KEY.search(text, m.end(), e) for m, e in zip(spans, ends)}
    return {i: k[1] for i, k in found.items() if k}


def pending_errors(text: str) -> list[str]:
    """Each pending entry must carry exactly its own key; no two entries share a key."""
    hk, rows = keys(text), ROW.findall(text)
    errors = [f"key {k} is used by {', '.join(i for i, v in hk.items() if v == k)}"
              for k in dict.fromkeys(hk.values()) if list(hk.values()).count(k) > 1]
    for i in dict.fromkeys(r for r in rows if "~" in r):
        key = i[2:]
        if i not in hk:
            errors.append(f"{i} has no **Key.** line")
        elif hk[i] != key:
            errors.append(f"{i} has **Key.** {hk[i]}, expected {key}")
    return errors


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
    errors += pending_errors(text)
    refs = {"DECISIONS.md": PENDING.findall(text), **{n: PENDING.findall(s) for n, s in (others or {}).items()}}
    for name, found in refs.items():
        errors += [f"{name}: {r} has no index row" for r in dict.fromkeys(found) if r not in rows]
        if final:
            errors += [f"{name}: {r} is still pending: run stamp" for r in dict.fromkeys(found)]
    if final:
        errors += [f"{i} is still pending: run stamp" for i in dict.fromkeys(rows) if "~" in i]
    if base is not None:
        old, top, bk, hk = set(ROW.findall(base)), max(numbers(base), default=0), keys(base), keys(text)
        errors += [f"{i} is new but not above main's D{top}: unstamp, merge main, stamp"
                   for i in dict.fromkeys(rows) if i not in old and legacy(i) and int(i[1:]) <= top]
        errors += [f"{i} is newly numbered but has no **Key.**: it could not be unstamped"
                   for i in dict.fromkeys(rows) if i not in old and legacy(i) and i not in hk]
        errors += [f"{i} is {hk.get(i, 'keyless')} here but {k} on main: unstamp, merge main, stamp"
                   for i, k in bk.items() if i in rows and hk.get(i) != k]
    return errors


def stamp(text: str, base: str) -> dict[str, str]:
    """Map each pending index-row id to the next free number, in row order."""
    nxt = max(numbers(base) + numbers(text), default=0) + 1
    pending = list(dict.fromkeys(i for i in ROW.findall(text) if "~" in i))
    mapping = {p: f"D{nxt + n}" for n, p in enumerate(pending)}
    if nxt + len(pending) - 1 > LEGACY_MAX:
        sys.exit(f"stamp would assign {', '.join(mapping.values())}, past D{LEGACY_MAX}: "
                 "D1001 and up belong to the global log")
    return mapping


def apply(text: str, mapping: dict[str, str]) -> str:
    return PENDING.sub(lambda m: mapping.get(m[0], m[0]), text)


def write_atomic(path: Path, text: str) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(text, encoding="utf-8")
    os.replace(tmp, path)


def rewrite(root: Path, mapping: dict[str, str], pattern: re.Pattern[str]) -> None:
    """Apply `mapping` in the scope, other files first and the log last."""
    log = root / LOG
    for path in [p for p in scope(root) if p != log] + [log]:
        old = path.read_text(encoding="utf-8")
        new = pattern.sub(lambda m: mapping.get(m[0], m[0]), old)
        if new != old:
            write_atomic(path, new)


def stamp_tree(root: Path, base: str) -> dict[str, str]:
    """Stamp the scope under `root`; refuses to resume an interrupted stamp from another base."""
    text = (root / LOG).read_text(encoding="utf-8")
    mapping, mark = stamp(text, base), root / MARK
    if mark.exists() and not mapping:  # interrupted after the log write: the stamp is complete
        done = json.loads(mark.read_text(encoding="utf-8"))
        mark.unlink()
        return done
    if mark.exists() and json.loads(mark.read_text(encoding="utf-8")) != mapping:
        sys.exit("an interrupted stamp used another base: rerun against that base, or run unstamp")
    if errors := pending_errors(text):
        sys.exit("; ".join(errors))
    if not mapping:
        return mapping
    write_atomic(mark, json.dumps(mapping))
    rewrite(root, mapping, PENDING)
    mark.unlink()
    return mapping


def unstamp_tree(root: Path, base: str) -> dict[str, str]:
    """Restore pending references: an interrupted stamp's, else the numbers new since `base`."""
    log, mark = (root / LOG).read_text(encoding="utf-8"), root / MARK
    if mark.exists():
        back = {n: p for p, n in json.loads(mark.read_text(encoding="utf-8")).items()}
    else:
        old, top = set(keys(base).values()), max(numbers(base), default=0)
        back = {i: f"D~{k}" for i, k in keys(log).items() if legacy(i) and k not in old}
        if any(int(i[1:]) <= top for i in back):
            sys.exit(f"a new number is not above the base's D{top}: unstamp before merging main")
    if not back:
        return back
    rewrite(root, back, NUMBER_TOKEN)
    mark.unlink(missing_ok=True)
    return back


def base_text(ref: str) -> str:
    out = subprocess.run(["git", "show", f"{ref}:{LOG}"], capture_output=True, text=True)
    if out.returncode:
        sys.exit(f"cannot read {LOG} from {ref}: {out.stderr.strip()}")
    return out.stdout


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("cmd", choices=["check", "stamp", "unstamp"])
    ap.add_argument("--final", action="store_true", help="check: reject pending ids (merge queue)")
    ap.add_argument("--base", help="check: new numbers must exceed this ref's; stamp: ref holding the log (default origin/main); unstamp: default the merge-base with origin/main")
    args = ap.parse_args(argv)
    root = Path(".")
    if args.cmd == "check":
        others = {str(p.relative_to(root / LOG.parent)): p.read_text(encoding="utf-8")
                  for p in scope(root) if p != root / LOG}
        base = base_text(args.base) if args.base else None
        errors = check((root / LOG).read_text(encoding="utf-8"), args.final, others, base)
        errors += [f"{MARK} exists: an interrupted stamp; rerun stamp or run unstamp"] * (root / MARK).exists()
        print("\n".join(errors) or "decision log ok")
        return 1 if errors else 0
    if args.cmd == "unstamp":
        ref = args.base or subprocess.run(["git", "merge-base", "HEAD", "origin/main"],
                                          capture_output=True, text=True, check=True).stdout.strip()
        mapping = unstamp_tree(root, base_text(ref))
    else:
        mapping = stamp_tree(root, base_text(args.base or "origin/main"))
    print("\n".join(f"{p} -> {n}" for p, n in mapping.items()) or "nothing to do")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
