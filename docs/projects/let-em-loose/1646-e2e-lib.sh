# shellcheck shell=bash
# Pure checks and the read-back for 1646-e2e-run.sh --check. Sourced; defines functions only, no side effects.
# Tested by 1646-e2e-lib.test.sh with fakes.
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

# check_run: the --check read-back. Read hooks only (the caller defines them; there is no write hook). A read that
# exits non-zero is refused even if it printed something that parses:
#   hook_marker (the seed marker JSON), hook_board_list (inbox_list JSON), hook_bbp_rows (bbp inbox row count),
#   hook_why_claims A2 (`bbp why --claim A2`, a newline, `bbp claims`).
# It reports exactly what it read. BBP records that the task's human principal accepted A2, not who or through
# which client, so the actor and the claude.ai path are named as not checked: they need the operator's evidence.
check_run() {
  local m a2 budget task card list rows body
  m=$(hook_marker) && [ -n "$m" ] || { echo "refused: no seed marker: run the seed step first" >&2; return 1; }
  a2=$(jq -er .a2 <<<"$m" 2>/dev/null) && budget=$(jq -er .budget <<<"$m") && task=$(jq -er .task <<<"$m") \
    || { echo "refused: the seed marker lacks task, a2 or budget" >&2; return 1; }
  card=$(jq -r '.card // "none"' <<<"$m")
  list=$(hook_board_list) || { echo "refused: inbox_list failed" >&2; return 1; }
  rows=$(task_rows "$task" <<<"$list" 2>/dev/null) || { echo "refused: inbox_list is not a JSON list" >&2; return 1; }
  [ "$rows" = 0 ] || { echo "refused: the board still shows an open row for $task" >&2; return 1; }
  rows=$(hook_bbp_rows) || { echo "refused: bbp inbox failed" >&2; return 1; }
  [ "$rows" = 0 ] || { echo "refused: bbp inbox still has an escalation for $task" >&2; return 1; }
  body=$(hook_why_claims "$a2") || { echo "refused: bbp why or bbp claims failed" >&2; return 1; }
  approved_check "$a2" "$budget" <<<"$body" || return 1
  cat <<EOT
=== READ-BACK OK (card #$card, task $task, A2 msg $a2)
Checked: no open row for $task on the inbox board or in bbp inbox; A2's last step is a BBP Human accept
(Escalated -> Accepted); A2 is Accepted with budget $budget, unchanged.
Not checked: who approved, or that it went through the claude.ai connector. BBP records only that the task's human
principal acted. The evidence for that half of #1642 is the claude.ai conversation with the inbox_act dry run and
the approve at the same rev; add its link to card #$card.
EOT
}
