"""Compare the GitHub merge queue with the shadow Forgejo queue (card #1672).

Reads two JSON Lines files of queue entries, one per forge, and prints the
pass-mark report defined in docs/design/forgejo-pilot.md.

The unit is one enqueue attempt. The bridge gives each GitHub enqueue an
`attempt` id and the shadow attempt it starts carries the same id, so a PR
re-entering the queue on the same head is a new pair, never merged with an
earlier one. A duplicate attempt id in one file is an error. A pair counts
only when both sides tested the same PR, head and base.

An attempt the bridge refused to copy (fork, untrusted author or unverifiable
provenance) is an `excluded` GitHub record with a reason. It never runs on
Hive, so it makes no pair and is not "GitHub only", but it stays among GitHub's
attempts, so it counts against coverage, and the report lists exclusions by
reason. `excluded` is refused in the Forgejo file.

At least MIN_COVERAGE of GitHub's attempts must be paired. Every mark reports how many pairs were eligible and how many it used. A mark
passes only when it used at least MIN_SAMPLES pairs and at least
MIN_COVERAGE of the eligible ones, so entries that never started or never
finished cannot quietly leave a timing gate. Ejections are judged only on
pairs that reached a final outcome on both sides.

Queue wait is judged end to end, from the shared GitHub enqueue to each
forge's first merge test, so a late shadow enqueue counts against Forgejo.
Each forge's wait from its own enqueue is printed as a diagnostic only.

The shadow runs Linux only, so GitHub is judged on Linux too: Linux check
time and Linux-caused ejections. GitHub's all-platform figures are printed
beside them for context and never feed a pass mark.

Usage: forgejo_pilot_compare.py GITHUB.jsonl FORGEJO.jsonl
Exit status: 0 when every mark passes, 1 when one fails or lacks data,
2 on bad input.
"""

from __future__ import annotations

import json
import math
import re
import statistics
import sys
from collections.abc import Callable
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
    EXCLUDED = "excluded"


QUEUE_WAIT_RATIO = 0.5
CHECK_TIME_RATIO = 0.7
MIN_SAMPLES = 30
MIN_COVERAGE = 0.8


@dataclass(frozen=True)
class Entry:
    """One merge-queue attempt on one forge."""

    attempt: str
    pr: int
    head_sha: str
    base_sha: str
    enqueued_at: datetime
    started_at: datetime | None
    outcome: Outcome
    failed_platform: str | None
    linux_check_seconds: float | None
    reason: str | None = None  # why the bridge refused to copy it; only on `excluded`

    @property
    def wait_seconds(self) -> float | None:
        if self.started_at is None:
            return None
        return (self.started_at - self.enqueued_at).total_seconds()

    @property
    def terminal(self) -> bool:
        return self.outcome not in (Outcome.UNFINISHED, Outcome.EXCLUDED)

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
    mismatch: int
    github_only: int
    forgejo_only: int
    excluded: dict[str, int]  # reason -> attempts never copied to Forgejo


@dataclass(frozen=True)
class Mark:
    name: str
    eligible: int
    used: int
    github: float | None
    forgejo: float | None
    limit: float | None
    met: bool

    @property
    def covered(self) -> bool:
        return self.used >= MIN_SAMPLES and self.used >= MIN_COVERAGE * self.eligible

    @property
    def passed(self) -> bool:
        return self.covered and self.met


def required_text(raw: dict[str, object], key: str) -> str:
    """A non-empty string field; null, empty or non-string values are refused."""
    value = raw.get(key)
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{key} must be a non-empty string, got {value!r}")
    return value


PLATFORMS = frozenset({"linux", "windows", "macos"})
SHADOW_PLATFORMS = frozenset({"linux"})
EXCLUSION_REASONS = frozenset({"fork", "author", "unverifiable"})
REVISION = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?")


def revision(raw: dict[str, object], key: str) -> str:
    """An exact lowercase SHA-1 or SHA-256 commit id."""
    value = raw.get(key)
    if not isinstance(value, str) or not REVISION.fullmatch(value):
        raise ValueError(f"{key} must be a full commit id, got {value!r}")
    return value


def pr_number(value: object) -> int:
    """A positive integer PR number; booleans, floats and strings are refused."""
    if isinstance(value, bool) or not isinstance(value, int) or value <= 0:
        raise ValueError(f"pr must be a positive integer, got {value!r}")
    return value


def timestamp(value: object, key: str) -> datetime:
    """A timezone-aware ISO 8601 time."""
    if not isinstance(value, str):
        raise ValueError(f"{key} must be an ISO 8601 string, got {value!r}")
    parsed = datetime.fromisoformat(value)
    if parsed.tzinfo is None:
        raise ValueError(f"{key} must carry a timezone, got {value!r}")
    return parsed


def duration(value: object) -> float | None:
    """A finite, non-negative number of seconds, or None when not measured."""
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ValueError(f"linux_check_seconds must be a number, got {value!r}")
    seconds = float(value)
    if not math.isfinite(seconds) or seconds < 0:
        raise ValueError(f"linux_check_seconds must be finite and >= 0, got {value!r}")
    return seconds


def platform_of(value: object, outcome: Outcome, allowed: frozenset[str]) -> str | None:
    """The failed platform: required on an ejection, one of `allowed` when given."""
    if value is None:
        if outcome is Outcome.EJECTED:
            raise ValueError("an ejected attempt needs failed_platform")
        return None
    if value not in allowed:
        raise ValueError(f"failed_platform must be one of {sorted(allowed)}, got {value!r}")
    return str(value)


def exclusion(raw: dict[str, object], outcome: Outcome, allowed: bool) -> str | None:
    """The reason on an `excluded` record; excluded attempts carry no measurements."""
    reason = raw.get("reason")
    if outcome is not Outcome.EXCLUDED:
        if reason is not None:
            raise ValueError("reason is only valid on an excluded attempt")
        return None
    if not allowed:
        raise ValueError("excluded is only valid in the GitHub file")
    if reason not in EXCLUSION_REASONS:
        raise ValueError(f"excluded needs a reason in {sorted(EXCLUSION_REASONS)}, got {reason!r}")
    for key in ("started_at", "failed_platform", "linux_check_seconds"):
        if raw.get(key) is not None:
            raise ValueError(f"an excluded attempt cannot carry {key}")
    return str(reason)


def parse_entry(raw: dict[str, object], platforms: frozenset[str] = PLATFORMS,
                allow_excluded: bool = True) -> Entry:
    """Build an Entry from one JSON object; raise ValueError on a bad record.

    Only well-formed records enter the cohort: exact commit ids (so unknown
    revisions never pair), timezone-aware times with the start not before the
    enqueue, finite non-negative durations, and a known platform on every
    ejection (so an unattributed failure never counts as non-Linux).
    """
    try:
        outcome = Outcome(raw["outcome"])
        enqueued = timestamp(raw.get("enqueued_at"), "enqueued_at")
        started_raw = raw.get("started_at")
        started = None if started_raw is None else timestamp(started_raw, "started_at")
        if started is not None and started < enqueued:
            raise ValueError("started_at is before enqueued_at")
        return Entry(
            attempt=required_text(raw, "attempt"),
            pr=pr_number(raw.get("pr")),
            head_sha=revision(raw, "head_sha"),
            base_sha=revision(raw, "base_sha"),
            enqueued_at=enqueued,
            started_at=started,
            outcome=outcome,
            failed_platform=platform_of(raw.get("failed_platform"), outcome, platforms),
            linux_check_seconds=duration(raw.get("linux_check_seconds")),
            reason=exclusion(raw, outcome, allow_excluded),
        )
    except (KeyError, TypeError, ValueError) as err:
        raise ValueError(f"bad queue entry {raw!r}: {err}") from err


def load(path: Path, platforms: frozenset[str] = PLATFORMS, allow_excluded: bool = True) -> list[Entry]:
    """Read a JSON Lines file of entries; reject a repeated attempt id.

    `platforms` limits failure attribution: the Linux-only shadow passes
    SHADOW_PLATFORMS, so a Windows or macOS failure there is refused rather
    than counted as a measured non-Linux ejection. `allow_excluded` is False
    for the Forgejo file: nothing excluded ever runs there.
    """
    entries: list[Entry] = []
    seen: set[str] = set()
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip():
            continue
        try:
            entry = parse_entry(json.loads(line), platforms, allow_excluded)
        except (json.JSONDecodeError, ValueError) as err:
            raise ValueError(f"{path}:{number}: {err}") from err
        if entry.attempt in seen:
            raise ValueError(f"{path}:{number}: duplicate attempt {entry.attempt!r}")
        seen.add(entry.attempt)
        entries.append(entry)
    return entries


def pair(github: list[Entry], forgejo: list[Entry]) -> Pairing:
    """Match by attempt id; keep only pairs that tested the same PR, head and base.

    An excluded GitHub attempt makes no pair; one that nonetheless ran on
    Forgejo means the bridge's gate failed, which is an error, not a statistic.
    """
    by_attempt = {entry.attempt: entry for entry in forgejo}
    pairs: list[Pair] = []
    mismatch = 0
    excluded: dict[str, int] = {}
    for gh_entry in github:
        fj_entry = by_attempt.get(gh_entry.attempt)
        if gh_entry.outcome is Outcome.EXCLUDED:
            if fj_entry is not None:
                raise ValueError(f"excluded attempt {gh_entry.attempt!r} ran on Forgejo")
            excluded[str(gh_entry.reason)] = excluded.get(str(gh_entry.reason), 0) + 1
            continue
        if fj_entry is None:
            continue
        same = (fj_entry.pr, fj_entry.head_sha, fj_entry.base_sha) == (
            gh_entry.pr, gh_entry.head_sha, gh_entry.base_sha)
        if not same:
            mismatch += 1
            continue
        pairs.append(Pair(gh_entry, fj_entry))
    copyable = {e.attempt for e in github if e.outcome is not Outcome.EXCLUDED}
    return Pairing(
        pairs=pairs,
        mismatch=mismatch,
        github_only=len(copyable - by_attempt.keys()),
        forgejo_only=len(by_attempt.keys() - {entry.attempt for entry in github}),
        excluded=excluded,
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


Measure = Callable[[Pair], tuple[float | None, float | None]]


def ratio_mark(name: str, pairs: list[Pair], measure: Measure,
               stat: Callable[[list[float]], float | None], ratio: float) -> Mark:
    """Compare stat(forgejo) with ratio * stat(github) over pairs measured on both sides."""
    used = [(a, b) for p in pairs for a, b in [measure(p)] if a is not None and b is not None]
    github = stat([a for a, _ in used])
    forgejo = stat([b for _, b in used])
    if github is None or forgejo is None:
        return Mark(name, len(pairs), len(used), github, forgejo, None, met=False)
    limit = github * ratio
    return Mark(name, len(pairs), len(used), github, forgejo, limit, met=forgejo <= limit)


def end_to_end_wait(p: Pair) -> tuple[float | None, float | None]:
    """Wait the user sees: from the shared GitHub enqueue to each forge's first merge test.

    The bridge enqueues the shadow copy after GitHub does, so measuring Forgejo
    from its own enqueue would hide that delay. A shadow start before the
    GitHub enqueue is impossible evidence and leaves the pair unmeasured.
    """
    origin = p.github.enqueued_at
    github = p.github.wait_seconds
    if p.forgejo.started_at is None:
        return github, None
    forgejo = (p.forgejo.started_at - origin).total_seconds()
    return github, forgejo if forgejo >= 0 else None


def native_wait(p: Pair) -> tuple[float | None, float | None]:
    """Each forge's wait from its own enqueue: a diagnostic, never a pass mark."""
    return p.github.wait_seconds, p.forgejo.wait_seconds


def check_time(p: Pair) -> tuple[float | None, float | None]:
    return p.github.linux_check_seconds, p.forgejo.linux_check_seconds


def ejection_mark(pairs: list[Pair]) -> Mark:
    """Linux-caused ejections per attempt, over pairs final on both sides."""
    name = "Linux-caused ejections per attempt"
    final = [p for p in pairs if p.github.terminal and p.forgejo.terminal]
    if not final:
        return Mark(name, len(pairs), 0, None, None, None, met=False)
    github = sum(p.github.linux_ejected for p in final) / len(final)
    forgejo = sum(p.forgejo.linux_ejected for p in final) / len(final)
    return Mark(name, len(pairs), len(final), github, forgejo, github, met=forgejo <= github)


def marks(pairs: list[Pair]) -> list[Mark]:
    """The three forge pass marks over matched Linux, paired attempts."""
    return [
        ratio_mark("end-to-end queue wait p90 (s)", pairs, end_to_end_wait, p90, QUEUE_WAIT_RATIO),
        ratio_mark("Linux check time median (s)", pairs, check_time, median, CHECK_TIME_RATIO),
        ejection_mark(pairs),
    ]


def diagnostics(pairs: list[Pair]) -> list[Mark]:
    """Figures printed for understanding, never part of the verdict."""
    return [ratio_mark("native queue wait p90 (s)", pairs, native_wait, p90, QUEUE_WAIT_RATIO)]


def context(github: list[Entry]) -> dict[str, float | None]:
    """GitHub's all-platform figures, reported beside the marks, never judged."""
    waits = [e.wait_seconds for e in github if e.wait_seconds is not None]
    final = [e for e in github if e.terminal]
    ejected = sum(e.outcome is Outcome.EJECTED for e in final)
    return {
        "attempts": float(len(github)),
        "queue wait p90 (s)": p90(waits),
        "ejections per final attempt": ejected / len(final) if final else None,
    }


def verdict(mark: Mark) -> str:
    if not mark.covered:
        return "NO DATA"
    return "PASS" if mark.met else "FAIL"


def report(github: list[Entry], forgejo: list[Entry]) -> tuple[str, bool]:
    """Render the report; return it with whether every mark passed."""
    pairing = pair(github, forgejo)
    results = marks(pairing.pairs)
    paired_enough = bool(github) and len(pairing.pairs) >= MIN_COVERAGE * len(github)
    lines = [
        f"{'OK' if paired_enough else 'NO DATA':8} GitHub attempts: {len(github)}, "
        f"paired: {len(pairing.pairs)} (needs {MIN_COVERAGE:.0%})",
        f"not compared: PR/head/base mismatch {pairing.mismatch}, "
        f"GitHub only {pairing.github_only}, Forgejo only {pairing.forgejo_only}",
        f"never copied (counted against coverage): {sum(pairing.excluded.values())}"
        + "".join(f", {reason} {count}" for reason, count in sorted(pairing.excluded.items())),
        f"gates: at least {MIN_SAMPLES} pairs and {MIN_COVERAGE:.0%} of eligible pairs per mark",
        "",
    ]
    for mark in results:
        lines.append(
            f"{verdict(mark):8} {mark.name}: used {mark.used}/{mark.eligible}, "
            f"GitHub {fmt(mark.github)}, Forgejo {fmt(mark.forgejo)}, limit {fmt(mark.limit)}"
        )
    lines.append("")
    lines.append("Diagnostics (each forge from its own enqueue; not judged):")
    lines.extend(
        f"  {d.name}: used {d.used}/{d.eligible}, GitHub {fmt(d.github)}, Forgejo {fmt(d.forgejo)}"
        for d in diagnostics(pairing.pairs)
    )
    lines.append("")
    lines.append("GitHub, all platforms (context only):")
    lines.extend(f"  {name}: {fmt(value)}" for name, value in context(github).items())
    return "\n".join(lines), paired_enough and all(mark.passed for mark in results)


def fmt(value: float | None) -> str:
    return "n/a" if value is None else f"{value:.2f}"


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        github = load(Path(argv[1]))
        forgejo = load(Path(argv[2]), SHADOW_PLATFORMS, allow_excluded=False)
        text, passed = report(github, forgejo)
    except (OSError, ValueError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 2
    print(text)
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
