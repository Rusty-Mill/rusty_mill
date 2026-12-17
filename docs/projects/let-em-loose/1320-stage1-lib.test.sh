#!/bin/bash
# Offline fixtures for 1320-stage1-lib.sh: stand-in binaries, no provider, host, model or network.
#   bash docs/projects/let-em-loose/1320-stage1-lib.test.sh
# Covers the three bugs of the #1320 run: shadow() with no builder rows ended the script, the call
# watcher ran on after the lens run had ended, and the resume script refused to run a second time.
set -euo pipefail
HERE=$(cd -- "$(dirname -- "$0")" && pwd)
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
OUT=$W/out; BIN=$W/bin; D=$W/bbp; T=$W; TASK=t; CFG=$W/lens.json; STATE=$W/state
MAX_CALLS=5; MAX_SHADOW_USD=1; mkdir -p "$OUT" "$BIN"
die() { echo "STOP: $*" >&2; exit 1; }   # callers that must survive run it in a subshell
. "$HERE/1320-stage1-lib.sh"
bad=0
ok()   { echo "ok   $1"; }
fail() { echo "FAIL $1"; bad=1; }
check() { # NAME WANT GOT
  if [ "$2" = "$3" ]; then ok "$1"; else fail "$1: got '$3', want '$2'"; fi
}
# stand-ins: bbp inbox prints an empty inbox; rusty_orch lens run prints N pass lines, then exits
printf '#!/bin/bash\necho "{}"\n' > "$BIN/bbp"
printf '#!/bin/bash\nfor i in $(seq "${FAKE_PASSES:-2}"); do echo "pass $i"; done; echo "done"\n' > "$BIN/rusty_orch"
chmod +x "$BIN"/*

# 1. no builders yet: shadow and calls are 0 and do not end a pipefail script
check "shadow with no builder rows is 0" 0 "$(shadow)"
check "calls with no lens output is 0"   0 "$(calls)"
out=$(check_stops) && ok "check_stops passes with no builders" || fail "check_stops with no builders: $out"
# 2. with rows: the cost adds up (1M in at $4 + 0.5M out at $20 = 14)
echo '{"tokens_in":1000000,"tokens_out":500000}' > "$OUT/row-3.json"
check "shadow sums builder rows" 14 "$(shadow)"
if (check_stops >/dev/null 2>&1); then fail "shadow over the ceiling stops"; else ok "shadow over the ceiling stops"; fi
rm "$OUT/row-3.json"

# 3. the watcher returns soon after the lens run ends (it used to sleep on a zombie)
export WATCH_SECS=1
start=$SECONDS
FAKE_PASSES=2 lens_run designs >"$W/lr.log" 2>&1 || fail "lens_run failed: $(cat "$W/lr.log")"
took=$((SECONDS - start))
[ "$took" -le 5 ] && ok "lens_run returns after the child ends (${took}s)" || fail "lens_run took ${took}s"
check "lens call lines are counted" 2 "$(calls)"
# a second run of the same label does not overwrite the first
FAKE_PASSES=1 lens_run designs >"$W/lr.log" 2>&1 || fail "second lens_run failed"
[ -e "$OUT/lens-designs.2.out" ] && ok "second run of a label gets its own file" || fail "second run overwrote"
check "calls add up across runs" 3 "$(calls)"
# the watcher kills a run that passes the line
printf '#!/bin/bash\nfor i in $(seq 10); do echo "pass $i"; done; sleep 60\n' > "$BIN/rusty_orch"
start=$SECONDS
( lens_run runaway >"$W/lr.log" 2>&1 ) || true
[ $((SECONDS - start)) -le 10 ] && ok "a runaway lens run is killed past MAX_CALLS" || fail "runaway not killed"
rm -f "$OUT"/lens-*

# 4. resume: claims are picked per claim, so a second resume is allowed
printf '%s\n' '{"claim":2,"status":"Open"}' '{"claim":3,"status":"Open"}' '{"claim":4,"status":"Dropped"}' > "$OUT/claims.jsonl"
claim_buildable 2 2>/dev/null && ok "an Open claim with no row is buildable" || fail "Open claim refused"
echo '{}' > "$OUT/row-3.json"
claim_buildable 2 2>/dev/null && ok "another builder's row does not block claim 2 (second resume)" || fail "second resume blocked"
claim_buildable 3 2>/dev/null && fail "a claim with a row is refused" || ok "a claim with a row is refused"
claim_buildable 4 2>/dev/null && fail "a Dropped claim is refused" || ok "a Dropped claim is refused"
claim_buildable 9 2>/dev/null && fail "an unknown claim is refused" || ok "an unknown claim is refused"
claim_buildable x 2>/dev/null && fail "a non-number is refused" || ok "a non-number is refused"
# duplicate ids and rows
no_duplicates 2 3 2>/dev/null && ok "distinct ids pass" || fail "distinct ids refused"
no_duplicates 2 2 2>/dev/null && fail "a repeated id is refused" || ok "a repeated id is refused"
row_free 2 2>/dev/null && ok "no row: free" || fail "free claim refused"
row_free 3 2>/dev/null && fail "a claim with a row is not free" || ok "a claim with a row is not free"
# stops are checked before each launch: both scripts call check_stops before builder run, and ceilings match
grep -B3 'builder run' "$HERE/1320-stage1-resume.sh" | grep -q check_stops && ok "resume checks stops before a builder" || fail "resume launches without check_stops"
grep -q "MAX_CALLS=$(jq .ceilings.task_calls "$HERE/1320/lens.json");" "$HERE/1320-stage1-run.sh" && ok "orch call ceiling equals MAX_CALLS" || fail "lens.json task_calls differs from MAX_CALLS"
# the resume script has no once-only guard left
grep -q 'resumes once' "$HERE/1320-stage1-resume.sh" && fail "resume still refuses a second run" || ok "resume has no once-only guard"
exit "$bad"
