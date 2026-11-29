# shellcheck shell=bash
# Pure checks for 1646-e2e-run.sh --check. Sourced; defines functions only. Tested by 1646-e2e-lib.test.sh.
# Every check prints why it refuses on stderr and returns 1.

# approved_check A2 BUDGET < `bbp why --claim A2` JSON, then a newline, then `bbp claims` JSON:
# A2's last step is a human accept (Escalated -> Accepted), and its budget is still BUDGET (D35: approving an
# irreversible claim accepts it and adds no budget).
approved_check() {
  local a2=$1 budget=$2 why claims
  IFS= read -r why || true; claims=$(cat)
  jq -e '.steps | last | .status == "Accepted" and .change.Status.rule.Human.accept == true' <<<"$why" >/dev/null 2>&1 \
    || { echo "refused: A2's last step is not a human accept" >&2; return 1; }
  jq -e --argjson a "$a2" --argjson b "$budget" 'any(.[]; .id == $a and .status == "Accepted" and .budget == $b)' \
    <<<"$claims" >/dev/null 2>&1 \
    || { echo "refused: claim $a2 is not Accepted with budget $budget in bbp claims" >&2; return 1; }
}

# task_rows TASK < inbox_list JSON: how many open rows the board shows for TASK.
task_rows() { jq --arg t "$1" '[.[] | select(.task == $t)] | length'; }
