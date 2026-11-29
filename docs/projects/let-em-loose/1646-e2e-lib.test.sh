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

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
