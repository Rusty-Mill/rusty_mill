#!/usr/bin/env python3
"""Compare two render-budget files (written by rusty_render_wgpu's budget test).

usage: render_budget.py BASE.json HEAD.json

Exits 1 when any counted metric of any scene is more than 15% worse in HEAD
than in BASE. Counts (passes, draws, copies, bytes, allocations) are exact and
gated; wall time is printed but never gated, since the CI GPU is a software
driver whose timing is noise. A scene missing from HEAD fails; one new in HEAD
is reported and passes.
"""
from __future__ import annotations

import json
import sys

LIMIT = 1.15
GATED = ("passes", "draws", "copies", "instance_bytes", "allocations")


def compare(base: dict, head: dict) -> tuple[list[str], list[str]]:
    """Return (report lines, failure lines)."""
    lines: list[str] = []
    failures: list[str] = []
    for scene, was in base.items():
        now = head.get(scene)
        if now is None:
            failures.append(f"{scene}: missing from head")
            continue
        for metric in GATED:
            a, b = was.get(metric, 0), now.get(metric, 0)
            worse = b > a * LIMIT
            lines.append(f"{scene:16} {metric:15} {a:>10} -> {b:>10}{'  WORSE' if worse else ''}")
            if worse:
                failures.append(f"{scene}: {metric} {a} -> {b} (more than 15% worse)")
        lines.append(f"{scene:16} {'ms (not gated)':15} {was.get('ms', 0):>10} -> {now.get('ms', 0):>10}")
    for scene in head.keys() - base.keys():
        lines.append(f"{scene:16} new scene, no base to compare")
    return lines, failures


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    with open(argv[1], encoding="utf-8") as f:
        base = json.load(f)
    with open(argv[2], encoding="utf-8") as f:
        head = json.load(f)
    lines, failures = compare(base, head)
    print("\n".join(lines))
    for failure in failures:
        print(f"::error::{failure}")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
