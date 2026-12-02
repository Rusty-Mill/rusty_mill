#!/bin/bash
# Tests for 1646-e2e-lib.sh. Fixtures only: no bbp, no board, no network.
#   bash docs/projects/let-em-loose/1646-e2e-lib.test.sh
set -euo pipefail
unset CDPATH
# shellcheck source=1646-e2e-lib.sh
. "$(dirname "$0")/1646-e2e-lib.sh"

fails=0
ok() { if "$@" 2>/dev/null >/dev/null; then echo "ok   $*"; else echo "FAIL expected pass: $*"; fails=$((fails + 1)); fi; }
no() { if "$@" 2>/dev/null >/dev/null; then echo "FAIL expected refusal: $*"; fails=$((fails + 1)); else echo "ok   refused: $*"; fi; }
eq() { if [ "$1" = "$2" ]; then echo "ok   $3"; else echo "FAIL $3: got '$1', want '$2'"; fails=$((fails + 1)); fi; }

step() { jq -nc --arg s "$1" --argjson r "$2" '{status: $s, change: {Status: {from: "Escalated", rule: $r}}}'; }
why() { jq -nc --argjson last "$1" '{claim: 7, steps: [{status: "Open", change: "Posted"}, $last]}'; }
claims() { jq -nc --arg s "$1" --argjson b "$2" '[{id: 3, status: "Open", budget: 8}, {id: 7, status: $s, budget: $b}]'; }
ac() { printf '%s\n%s\n' "$1" "$2" | approved_check 7 8; }

ok ac "$(why "$(step Accepted '{"Human":{"accept":true}}')")" "$(claims Accepted 8)"
no ac "$(why "$(step Dropped '{"Human":{"accept":false}}')")" "$(claims Dropped 8)"
no ac "$(why "$(step Accepted '{"AcceptLine":{"accept_at":12,"support_authors":2,"min_authors":2}}')")" "$(claims Accepted 8)"
no ac "$(why "$(step Accepted '{"Human":{"accept":true}}')")" "$(claims Accepted 9)"
no ac "$(why "$(step Accepted '{"Human":{"accept":true}}')")" "$(claims Escalated 8)"
no ac '' ''

eq "$(task_rows lel-1646-e2e <<<'[{"task":"lel-1646-e2e"},{"task":"other"}]')" 1 "task_rows counts the task's rows"
eq "$(task_rows lel-1646-e2e <<<'[]')" 0 "task_rows on an empty inbox"

# ---- check_run: read-only, and it claims only what it read
SENT=$(mktemp); trap 'rm -f "$SENT"' EXIT
reset() {
  MK='{"task":"lel-1646-e2e","a2":7,"budget":8,"card":12,"state":"linked"}'; BOARD='[]'; BROWS=0
  WHY=$(why "$(step Accepted '{"Human":{"accept":true}}')"); CL=$(claims Accepted 8)
  FAIL_BOARD=; FAIL_BBP=; FAIL_WHY=; : >"$SENT"
}
hook_marker() { echo "$MK"; }
hook_board_list() { echo "$BOARD"; [ -z "$FAIL_BOARD" ]; }
hook_bbp_rows() { echo "$BROWS"; [ -z "$FAIL_BBP" ]; }
hook_why_claims() { printf '%s\n%s\n' "$WHY" "$CL"; [ -z "$FAIL_WHY" ]; }
# Any write from --check lands in a file, so it survives the $(...) subshell; none must happen.
hook_marker_write() { echo "marker_write" >>"$SENT"; return 1; }
hook_api() { echo "api $1" >>"$SENT"; return 1; }
reset; out=$(check_run 2>&1) && echo "ok   check_run passes on an approved A2" || { echo "FAIL check_run: $out"; fails=$((fails + 1)); }
eq "$(wc -l <"$SENT" | tr -d ' ')" 0 "check_run writes nothing (no marker write, no board call)"
grep -q '^=== READ-BACK OK' <<<"$out" && echo "ok   it reports a read-back, not a PASS" || { echo "FAIL no READ-BACK line"; fails=$((fails + 1)); }
grep -q 'Not checked: who approved, or that it went through the claude.ai connector' <<<"$out" \
  && echo "ok   it names the actor and claude.ai path as not checked" || { echo "FAIL actor/path not named"; fails=$((fails + 1)); }
! grep -qiE 'PASS|approved from (claude|the inbox)' <<<"$out" && echo "ok   it claims no PASS or claude.ai approval" \
  || { echo "FAIL it overclaims: $out"; fails=$((fails + 1)); }
cr() { check_run; }
reset; MK=; no cr
reset; MK='{"task":"lel-1646-e2e","a2":7}'; no cr
reset; BOARD='[{"task":"lel-1646-e2e"}]'; no cr
reset; BROWS=1; no cr
reset; WHY=$(why "$(step Accepted '{"AcceptLine":{"accept_at":12,"support_authors":2,"min_authors":2}}')"); no cr
reset; CL=$(claims Accepted 9); no cr
# A read that fails after printing a plausible body is refused, not trusted.
reset; FAIL_BOARD=1; no cr
reset; FAIL_BBP=1; no cr
reset; FAIL_WHY=1; no cr
reset; BOARD='not json'; no cr

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
