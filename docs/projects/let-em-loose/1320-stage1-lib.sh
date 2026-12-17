#!/bin/bash
# Shared stop rules and helpers for 1320-stage1-run.sh and 1320-stage1-resume.sh. Sourced, never run.
# Needs, from the caller: OUT BIN D TASK CFG STATE T MAX_CALLS MAX_SHADOW_USD, and die().
# Offline test: bash docs/projects/let-em-loose/1320-stage1-lib.test.sh

# One line per lens call. Zero when nothing ran yet. The lens report is buffered until a run ends, so this
# sees the current run late: the hard stop inside a run is lens.json ceilings.task_calls (orch's call
# meter), kept equal to MAX_CALLS. This count stops the next launch and kills a run that outgrew it.
calls() { cat "$OUT"/lens-*.out 2>/dev/null | grep -c '^pass ' || true; }

# Opus list $4 in / $20 out per MTok; tokens_in includes cache reads, so this overstates.
# With no builder rows yet it prints 0: a bare pipeline would end the script under pipefail.
shadow() {
  { cat "$OUT"/row-*.json 2>/dev/null || true; } \
    | jq -s '([.[].tokens_in]|add//0)*4/1e6 + ([.[].tokens_out]|add//0)*20/1e6'
}

check_stops() {
  local n s; n=$(( $(calls) + $(/usr/bin/find "$OUT" -name 'row-*.json' | wc -l) )); s=$(shadow)
  echo "meter: $n calls, \$$s shadow"
  [ "$n" -le "$MAX_CALLS" ] || die "more than $MAX_CALLS calls: paused, report to Nano"
  awk -v s="$s" -v m="$MAX_SHADOW_USD" 'BEGIN{exit !(s<=m)}' || die "shadow \$$s over \$$MAX_SHADOW_USD: paused"
  ! grep -rqs ProtectedPath "$OUT" || die "a protected_path write was refused: stop and report"
  "$BIN/bbp" inbox --dir "$D" --task "$TASK" --json yes > "$OUT/inbox.json"
  if grep -qi irreversible "$OUT/inbox.json"; then die "an irreversible claim is in the inbox: waits for Nano"; fi
}

# watch_calls PID: kill PID once the call count passes MAX_CALLS. Returns when PID is gone.
# A finished child stays a zombie until waited for, and kill -0 succeeds on a zombie, so test
# the process state: the loop used to run on after the lens run had ended.
watch_calls() {
  local pid=$1 st
  while st=$(ps -o stat= -p "$pid" 2>/dev/null) && [ -n "$st" ] && [ "${st#Z}" = "$st" ]; do
    [ "$(calls)" -le "$MAX_CALLS" ] || { kill "$pid" 2>/dev/null || true; break; }
    sleep "${WATCH_SECS:-30}"
  done
}

# lens_label LABEL: LABEL, or LABEL.2, LABEL.3 ... when a lens run of that name already left output.
# A resume must not overwrite an earlier run: calls() counts every lens-*.out.
lens_label() {
  local l=$1 i=1
  while [ -e "$OUT/lens-$l.out" ]; do i=$((i+1)); l=$1.$i; done
  echo "$l"
}

lens_run() { # $1 = label. Watched: killed when the call count passes the line.
  local label; label=$(lens_label "$1")
  echo "=== lens run $label $(date -u +%FT%TZ)"
  "$BIN/rusty_orch" lens run "$CFG" --bbp "$BIN/bbp" --dir "$D" --task "$TASK" --state "$STATE" \
    --experiment "$TASK" --repo "$T/repo" --max-passes 8 >"$OUT/lens-$label.out" 2>"$OUT/lens-$label.err" &
  local pid=$!
  watch_calls "$pid"
  wait "$pid" || echo "lens run $label ended non-zero: read $OUT/lens-$label.err"
  tail -n 1 "$OUT/lens-$label.out"; check_stops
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
