#!/bin/bash
# Shared stop rules and helpers for 1320-stage1-run.sh and 1320-stage1-resume.sh. Sourced, never run.
# Needs, from the caller: OUT BIN D TASK CFG STATE T MAX_SHADOW_USD, and die().
# Offline test: bash docs/projects/let-em-loose/1320-stage1-lib.test.sh

# A distinct prospective namespace prevents resuming a legacy run against an
# old lens-only meter. Both entry points and both Rust admissions share it.
CALL_METER_EXPERIMENT="$TASK-stage1-shared-v1"

require_shared_meter() {
  local help
  help=$("$BIN/rusty_orch" builder run --help) || die "could not check the builder's call-meter support"
  grep -q -- '--call-meter-experiment' <<<"$help" || die "this orch binary does not support the shared call meter"
}

# Opus list $4 in / $20 out per MTok; tokens_in includes cache reads, so this overstates.
# With no builder rows yet it prints 0: a bare pipeline would end the script under pipefail.
shadow() {
  { cat "$OUT"/row-*.json 2>/dev/null || true; } \
    | jq -s '([.[].tokens_in]|add//0)*4/1e6 + ([.[].tokens_out]|add//0)*20/1e6'
}

check_stops() {
  local s; s=$(shadow)
  echo "meter: \$$s shadow (the shared Rust meter enforces the call budget)"
  awk -v s="$s" -v m="$MAX_SHADOW_USD" 'BEGIN{exit !(s<=m)}' || die "shadow \$$s over \$$MAX_SHADOW_USD: paused"
  ! grep -rqs ProtectedPath "$OUT" || die "a protected_path write was refused: stop and report"
  "$BIN/bbp" inbox --dir "$D" --task "$TASK" --json yes > "$OUT/inbox.json" || die "could not verify the current inbox"
  if grep -qi irreversible "$OUT/inbox.json"; then die "an irreversible claim is in the inbox: waits for Nano"; fi
}

# lens_label LABEL: LABEL, or LABEL.2, LABEL.3 ... when a lens run of that name already left output.
# A resume must not overwrite an earlier run's evidence.
lens_label() {
  local l=$1 i=1
  while [ -e "$OUT/lens-$l.out" ]; do i=$((i+1)); l=$1.$i; done
  echo "$l"
}

lens_run() { # $1 = evidence label; Rust owns the persistent call budget.
  local label; label=$(lens_label "$1")
  echo "=== lens run $label $(date -u +%FT%TZ)"
  "$BIN/rusty_orch" lens run "$CFG" --bbp "$BIN/bbp" --dir "$D" --task "$TASK" --state "$STATE" \
    --experiment "$CALL_METER_EXPERIMENT" --repo "$T/repo" --max-passes 8 >"$OUT/lens-$label.out" 2>"$OUT/lens-$label.err" \
    || die "lens run $label failed: see $OUT/lens-$label.err"
  tail -n 1 "$OUT/lens-$label.out"; check_stops
}

builder_run() {
  local claim=$1 row; shift
  row_free "$claim" || die "claim $claim already built: its evidence stays"
  # Check after interactive claim selection, immediately before every launch.
  check_stops
  row=$("$BIN/rusty_orch" builder run "$CFG" --call-meter-experiment "$CALL_METER_EXPERIMENT" \
    --claim "$claim" "$@" 2>"$OUT/builder-$claim.err") \
    || die "builder on $claim refused or failed: see $OUT/builder-$claim.err"
  printf '%s\n' "$row" > "$OUT/row-$claim.json"
}

# claim_buildable ID: 0 when claim ID is an Open design claim with no builder row yet (one build per claim).
# Prints the reason on stderr otherwise. Reads $OUT/claims.jsonl.
claim_buildable() {
  local C=$1 S
  [[ $C =~ ^[0-9]+$ ]] || { echo "not a claim id: $C" >&2; return 1; }
  [ ! -e "$OUT/row-$C.json" ] || { echo "claim $C already has a builder row ($OUT/row-$C.json)" >&2; return 1; }
  S=$(jq -r --argjson c "$C" 'select(.claim == $c) | .status' "$OUT/claims.jsonl")
  [ "$S" = Open ] || { echo "claim $C is ${S:-not a design claim}, not Open" >&2; return 1; }
}

# no_duplicates ID...: 0 when no claim id repeats ("2 2" would write one claim's row and log twice).
no_duplicates() {
  local d; d=$(printf '%s\n' "$@" | sort | uniq -d | head -n1)
  [ -z "$d" ] || { echo "claim $d is listed twice" >&2; return 1; }
}

# row_free ID: 0 when claim ID has no builder row yet; checked again right before its output files open.
row_free() { [ ! -e "$OUT/row-$1.json" ] || { echo "claim $1 already has a builder row" >&2; return 1; }; }
