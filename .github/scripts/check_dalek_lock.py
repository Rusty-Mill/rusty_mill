"""Fail-closed guard for the RUSTSEC-2026-0620 exception in deny.toml.

cargo-deny ignores an advisory by ID, for every version. This check reads Cargo.lock and
allows each curve25519-dalek entry only if it is the approved 4.1.3 or a stable patched
release (>= 5.1.0, no prerelease or build suffix), from crates.io. Anything else fails,
prereleases included, which semver ranges in a cargo-deny ban would not catch.

    python3 .github/scripts/check_dalek_lock.py Cargo.lock

Remove it together with the advisory ignore. Stdlib only.
"""
from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path

CRATE = "curve25519-dalek"
APPROVED = "4.1.3"  # owner decision 2026-11-29: no fixed 4.x exists
FIRST_FIXED = (5, 1, 0)
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
STABLE = re.compile(r"(\d+)\.(\d+)\.(\d+)")


def rejection(package: dict[str, object]) -> str | None:
    """Return why a curve25519-dalek lock entry is not allowed, or None if it is."""
    version = package.get("version")
    if not isinstance(version, str):
        return "no version"
    if package.get("source") != CRATES_IO:
        return f"{version} is not from crates.io (source {package.get('source')!r})"
    if version == APPROVED:
        return None
    stable = STABLE.fullmatch(version)
    if stable is None:
        return f"{version} is a prerelease or carries build metadata"
    if tuple(int(part) for part in stable.groups()) < FIRST_FIXED:
        return f"{version} is affected (fixed in 5.1.0; only {APPROVED} is excepted)"
    return None


def problems(lock_text: str) -> list[str]:
    """Every disallowed curve25519-dalek entry in a Cargo.lock, as messages."""
    packages = tomllib.loads(lock_text).get("package", [])
    found = (rejection(p) for p in packages if p.get("name") == CRATE)
    return [f"RUSTSEC-2026-0620: {CRATE} {why}" for why in found if why is not None]


def main(argv: list[str]) -> int:
    if len(argv) != 2:
        print(f"usage: {argv[0]} Cargo.lock", file=sys.stderr)
        return 2
    found = problems(Path(argv[1]).read_text(encoding="utf-8"))
    for message in found:
        print(message, file=sys.stderr)
    if not found:
        print(f"{CRATE}: only {APPROVED} and stable >= 5.1.0 in {argv[1]}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
