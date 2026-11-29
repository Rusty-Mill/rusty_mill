#!/bin/bash
# Fixture check for the RUSTSEC-2026-0620 guard in deny.toml: the advisory ignore covers every
# version, so [bans] must still fail any affected curve25519-dalek except the excepted 4.1.3.
# Each case is a throwaway crate pinning one version; cargo-deny runs with the repo's deny.toml.
#   bash .github/scripts/test_deny_dalek_guard.sh
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
bad=0
case_() { # VERSION WANT(ok|fail)
  local d=$W/fx-${1//./-}
  mkdir -p "$d/src" && : >"$d/src/lib.rs"
  printf '[package]\nname = "fx"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n\n[dependencies]\ncurve25519-dalek = "=%s"\n\n[workspace]\n' "$1" >"$d/Cargo.toml"
  (cd "$d" && cargo generate-lockfile -q) || { echo "FAIL $1: could not resolve"; bad=1; return; }
  if cargo deny --manifest-path "$d/Cargo.toml" --config "$ROOT/deny.toml" check bans >"$d/out" 2>&1; then got=ok
  elif grep -q 'RUSTSEC-2026-0620' "$d/out"; then got=fail  # failed on the guard's own ban, not some other error
  else got=error; fi
  if [ "$got" = "$2" ]; then echo "ok   curve25519-dalek $1: bans $got"
  else echo "FAIL curve25519-dalek $1: bans $got, want $2"; sed 's/^/       /' "$d/out"; bad=1; fi
}
case_ 4.1.3 ok    # the excepted copy (owner decision 2026-11-29)
case_ 4.1.2 fail  # older affected
case_ 5.0.0 fail  # a regression from the lock's 5.1.0
case_ 5.1.0 ok    # fixed
exit "$bad"
