"""Compare the GitHub merge queue with the shadow Forgejo queue (card #1672).

Reads two JSON Lines files of queue entries, one per forge, and prints the
pass-mark report defined in docs/design/forgejo-pilot.md. The unit is a queue
entry keyed by PR number and head SHA. A pair counts only when both forges
tested the same head on the same base; the rest are counted, not compared.
The shadow runs Linux only, so GitHub is judged on Linux too: Linux check
time and Linux-caused ejections. GitHub's all-platform figures are printed
beside them for context and never feed a pass mark.

Usage: forgejo_pilot_compare.py GITHUB.jsonl FORGEJO.jsonl
Exit status: 0 when every pass mark holds, 1 when one fails or lacks data.
"""

from __future__ import annotations

import json
import statistics
import sys
from dataclasses import dataclass
from datetime import datetime
from enum import Enum
from pathlib import Path


class Outcome(Enum):
    MERGED = "merged"
    EJECTED = "ejected"
    WITHDRAWN = "withdrawn"
    SUPERSEDED = "superseded"
    UNFINISHED = "unfinished"


QUEUE_WAIT_RATIO = 0.5
CHECK_TIME_RATIO = 0.7


@dataclass(frozen=True)
class Entry:
    """One merge-queue entry on one forge."""

    pr: int
    head_sha: str
    base_sha: str
    enqueued_at: datetime
    started_at: datetime | None
    outcome: Outcome
    failed_platform: str | None
    linux_check_seconds: float | None

    @property
    def key(self) -> tuple[int, str]:
        return (self.pr, self.head_sha)

    @property
    def wait_seconds(self) -> float | None:
        if self.started_at is None:
            return None
        return (self.started_at - self.enqueued_at).total_seconds()

    @property
    def linux_ejected(self) -> bool:
        return self.outcome is Outcome.EJECTED and self.failed_platform == "linux"


@dataclass(frozen=True)
class Pair:
    github: Entry
    forgejo: Entry


@dataclass(frozen=True)
class Pairing:
    pairs: list[Pair]
    base_mismatch: int
    github_only: int
    forgejo_only: int


@dataclass(frozen=True)
class Mark:
    name: str
    github: float | None
    forgejo: float | None
    limit: float | None
    passed: bool


def parse_entry(raw: dict[str, object]) -> Entry:
    """Build an Entry from one JSON object; raise ValueError on a bad record."""
    try:
        started = raw.get("started_at")
        seconds = raw.get("linux_check_seconds")
        platform = raw.get("failed_platform")
        return Entry(
            pr=int(raw["pr"]),
            head_sha=str(raw["head_sha"]),
            base_sha=str(raw["base_sha"]),
            enqueued_at=datetime.fromisoformat(str(raw["enqueued_at"])),
            started_at=datetime.fromisoformat(str(started)) if started else None,
            outcome=Outcome(raw["outcome"]),
            failed_platform=str(platform) if platform else None,
            linux_check_seconds=float(seconds) if seconds is not None else None,
        )
    except (KeyError, TypeError, ValueError) as err:
        raise ValueError(f"bad queue entry {raw!r}: {err}") from err


def load(path: Path) -> list[Entry]:
    """Read a JSON Lines file of entries, skipping blank lines."""
    entries: list[Entry] = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            entries.append(parse_entry(json.loads(line)))
        except (json.JSONDecodeError, ValueError) as err:
            raise ValueError(f"{path}:{number}: {err}") from err
    return entries


def pair(github: list[Entry], forgejo: list[Entry]) -> Pairing:
    """Match entries by (PR, head SHA); keep only pairs tested on the same base."""
    by_key = {entry.key: entry for entry in forgejo}
    pairs: list[Pair] = []
    mismatch = 0
    for gh_entry in github:
        fj_entry = by_key.get(gh_entry.key)
        if fj_entry is None:
            continue
        if fj_entry.base_sha != gh_entry.base_sha:
            mismatch += 1
            continue
        pairs.append(Pair(gh_entry, fj_entry))
    github_keys = {entry.key for entry in github}
    return Pairing(
        pairs=pairs,
        base_mismatch=mismatch,
        github_only=len(github_keys - by_key.keys()),
        forgejo_only=len(by_key.keys() - github_keys),
    )


def p90(values: list[float]) -> float | None:
    """Nearest-rank 90th percentile; None for no data."""
    if not values:
        return None
    ordered = sorted(values)
    rank = max(1, -(-len(ordered) * 9 // 10))
    return ordered[rank - 1]


def median(values: list[float]) -> float | None:
    return statistics.median(values) if values else None


def ratio_mark(name: str, github: float | None, forgejo: float | None, ratio: float) -> Mark:
    """Pass when forgejo <= ratio * github; fail when either side has no data."""
    if github is None or forgejo is None:
        return Mark(name, github, forgejo, None, passed=False)
    limit = github * ratio
    return Mark(name, github, forgejo, limit, passed=forgejo <= limit)


def marks(pairs: list[Pair]) -> list[Mark]:
    """The three forge pass marks over matched Linux, paired entries."""
    started = [p for p in pairs if p.github.wait_seconds is not None and p.forgejo.wait_seconds is not None]
    timed = [
        p for p in pairs
        if p.github.linux_check_seconds is not None and p.forgejo.linux_check_seconds is not None
    ]
    wait = ratio_mark(
        "queue wait p90 (s)",
        p90([p.github.wait_seconds for p in started if p.github.wait_seconds is not None]),
        p90([p.forgejo.wait_seconds for p in started if p.forgejo.wait_seconds is not None]),
        QUEUE_WAIT_RATIO,
    )
    check = ratio_mark(
        "Linux check time median (s)",
        median([p.github.linux_check_seconds for p in timed if p.github.linux_check_seconds is not None]),
        median([p.forgejo.linux_check_seconds for p in timed if p.forgejo.linux_check_seconds is not None]),
        CHECK_TIME_RATIO,
    )
    return [wait, check, ejection_mark(pairs)]


def ejection_mark(pairs: list[Pair]) -> Mark:
    name = "Linux-caused ejections per entry"
    if not pairs:
        return Mark(name, None, None, None, passed=False)
    github = sum(p.github.linux_ejected for p in pairs) / len(pairs)
    forgejo = sum(p.forgejo.linux_ejected for p in pairs) / len(pairs)
    return Mark(name, github, forgejo, github, passed=forgejo <= github)


def context(github: list[Entry]) -> dict[str, float | None]:
    """GitHub's all-platform figures, reported beside the marks, never judged."""
    waits = [e.wait_seconds for e in github if e.wait_seconds is not None]
    ejected = sum(e.outcome is Outcome.EJECTED for e in github)
    return {
        "entries": float(len(github)),
        "queue wait p90 (s)": p90(waits),
        "ejections per entry": ejected / len(github) if github else None,
    }


def report(github: list[Entry], forgejo: list[Entry]) -> tuple[str, bool]:
    """Render the report; return it with whether every mark passed."""
    pairing = pair(github, forgejo)
    results = marks(pairing.pairs)
    lines = [
        f"paired entries: {len(pairing.pairs)}",
        f"not compared: base mismatch {pairing.base_mismatch}, "
        f"GitHub only {pairing.github_only}, Forgejo only {pairing.forgejo_only}",
        "",
    ]
    for mark in results:
        verdict = "PASS" if mark.passed else "FAIL"
        lines.append(
            f"{verdict}  {mark.name}: GitHub {fmt(mark.github)}, "
            f"Forgejo {fmt(mark.forgejo)}, limit {fmt(mark.limit)}"
        )
    lines.append("")
    lines.append("GitHub, all platforms (context only):")
    lines.extend(f"  {name}: {fmt(value)}" for name, value in context(github).items())
    return "\n".join(lines), all(mark.passed for mark in results)


def fmt(value: float | None) -> str:
    return "n/a" if value is None else f"{value:.2f}"


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        github, forgejo = load(Path(argv[1])), load(Path(argv[2]))
    except (OSError, ValueError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    text, passed = report(github, forgejo)
    print(text)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
