#!/usr/bin/env python3
"""Compare two render-budget files (written by rusty_render_wgpu's budget test).

usage: render_budget.py BASE.json HEAD.json

Exits 1 when any counted metric of any scene is more than 15% worse in HEAD
than in BASE. Counts (passes, draws, copies, bytes, allocations) are exact and
gated; wall time is printed but never gated, since the CI GPU is a software
driver whose timing is noise. A scene missing from HEAD fails; one new in HEAD
is reported and passes. Every gated counter must be a nonnegative integer on each
measured side (a scene in BASE, or in HEAD); a missing or invalid one fails, so an
incomplete report never reads as an improvement.
"""
from __future__ import annotations

import json
import sys

LIMIT_PERCENT = 115  # exact integer comparison: no float rounding at the boundary
GATED = ("passes", "draws", "copies", "instance_bytes", "allocations")


def invalid(side: str, scene: str, entry: object) -> list[str]:
    """Failures for gated counters of `entry` that are absent or not nonnegative integers."""
    if not isinstance(entry, dict):
        return [f"{scene}: {side} entry is not an object"]
    return [
        f"{scene}: {side} {metric} is missing or not a nonnegative integer"
        for metric in GATED
        if type(entry.get(metric)) is not int or entry[metric] < 0
    ]


def compare(base: dict, head: dict) -> tuple[list[str], list[str]]:
    """Return (report lines, failure lines)."""
    lines: list[str] = []
    failures: list[str] = []
    for scene, entry in head.items():
        failures += invalid("head", scene, entry)
    for scene, was in base.items():
        now = head.get(scene)
        if now is None:
            failures.append(f"{scene}: missing from head")
            continue
        bad = invalid("base", scene, was) + invalid("head", scene, now)
        if bad:
            failures += [f for f in bad if f not in failures]
            continue
        for metric in GATED:
            a, b = was[metric], now[metric]
            worse = b * 100 > a * LIMIT_PERCENT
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
