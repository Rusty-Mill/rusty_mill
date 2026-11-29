#!/bin/bash
# #1646 The seeded $0 end-to-end run (D253, D269): intent -> BBP claims -> a board card -> an escalation that
# Nano approves from claude.ai through the inbox connector (#1645). No model is called.
#   bash docs/projects/let-em-loose/1646-e2e-run.sh           # seed: open lel-1646-e2e, seed A2, card + link, stop
#   bash docs/projects/let-em-loose/1646-e2e-run.sh --check   # read back after Nano's Approve; writes nothing
# Run on BaileyAi as baileyrd from a checkout at /opt/lel/current's commit, after 1645-expose-inbox.sh.
# Reuses 1092-board-lib.sh's fixture flow with its own task and marker, and 1166-seed-inbox.sh unchanged (D269).
# The script never approves: Nano does, with inbox_act from claude.ai (dry run first, then the same rev; D35).
set -euo pipefail
unset CDPATH

REPO=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
HERE=$REPO/docs/projects/let-em-loose
SHA=$(git -C "$REPO" rev-parse --short HEAD)
BIN=/opt/lel/current/bin
D=/srv/lel/bbp
TOY=/srv/lel/toy
STATE=/var/lib/mill-board
HTTP=127.0.0.1:8787
MARKER=/var/lib/lel-deploy/1646-e2e.json   # root-owned, as #1092's: the board's user cannot forge it
LEL_HOST=${LEL_HOST:-baileyai}
R="sudo -H -u orch-runner"
MODE=${1:-seed}
# shellcheck source=1092-board-lib.sh
. "$HERE/1092-board-lib.sh"
# shellcheck source=1646-e2e-lib.sh
. "$HERE/1646-e2e-lib.sh"
FIXTURE_TASK=lel-1646-e2e
TASK=$FIXTURE_TASK

die() { echo "STOP: $*" >&2; exit 1; }
cd /
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# ---- 0. Pre-flight: read-only.
echo "=== 0. pre-flight ($MODE)"
case $MODE in seed|--check) ;; *) die "usage: $0 [--check]" ;; esac
command -v jq >/dev/null || die "jq is not installed"
host_check "$(hostname)" "$LEL_HOST" || die "wrong host"
[ "$(basename "$(readlink -f /opt/lel/current)")" = "$SHA" ] || die "/opt/lel/current is not this checkout ($SHA)"
curl -fsS -m 2 "http://$HTTP/health" >/dev/null || die "the inbox board is not answering on $HTTP"
sudo grep -q '^MILL_BOARD_ISSUER=https://' "$STATE/board.env" || die "no OAuth issuer: run 1645-expose-inbox.sh first"
TOKEN=${MB_TOKEN-}   # the connector's own credential, never the bootstrap admin token (#1645)
[ -n "$TOKEN" ] || die "set MB_TOKEN to the lel-inbox token: MB_TOKEN=\$(sudo cat $STATE/settings/lel-inbox.token) bash $0"
hook_api() {   # hook_api OP JSON -> the result body; the token stays in a header file descriptor
  curl -fsS -m 30 -H @<(printf 'Authorization: Bearer %s\n' "$TOKEN") \
    -H 'Content-Type: application/json' -d "$2" "http://$HTTP/api/$1"
}
marker() { sudo cat "$MARKER" 2>/dev/null || true; }
hook_marker_write() { printf '%s\n' "$1" >"$TMP/marker" && sudo install -D -o root -g root -m 0644 "$TMP/marker" "$MARKER"; }
hook_task_state() {
  local out rc=0
  out=$($R "$BIN/bbp" card --dir "$D" --task "$TASK" 2>&1 >/dev/null) || rc=$?
  lookup_state "$rc" "$out"
}
bbp_inbox_rows() { $R "$BIN/bbp" inbox --dir "$D" --task "$TASK" --json yes | jq length; }

if [ "$MODE" = --check ]; then
  # ---- Read-back: nothing open on the board or in bbp, A2 accepted by a human with no budget added.
  M=$(marker); [ -n "$M" ] || die "no $MARKER: run the seed step first"
  A2=$(jq -er .a2 <<<"$M"); BUDGET=$(jq -er .budget <<<"$M")
  [ "$(hook_api inbox_list '{}' | task_rows "$TASK")" = 0 ] || die "the board still shows an open row for $TASK"
  [ "$(bbp_inbox_rows)" = 0 ] || die "bbp inbox still has an escalation for $TASK"
  { $R "$BIN/bbp" why --dir "$D" --task "$TASK" --claim "$A2"; echo; $R "$BIN/bbp" claims --dir "$D" --task "$TASK"; } \
    | approved_check "$A2" "$BUDGET" || die "A2 (msg $A2) is not a human-approved claim with its budget unchanged"
  hook_marker_write "$(jq -c '.state = "approved"' <<<"$M")"   # the only write: the root-owned marker
  echo "=== PASS: card #$(jq -r .card <<<"$M") -> $TASK A2 (msg $A2) approved from the inbox; nothing left open."
  exit 0
fi

# ---- 1. Seed: the toy intent opened as $TASK, roster assigned, A2 seeded (escalates 'irreversible').
echo "=== 1. seed"
M=$(marker)
TSTATE=$(hook_task_state) || die "task lookup"
EXISTS=0; [ "$TSTATE" = exists ] && EXISTS=1
PLAN=$(fixture_plan "$M" "$EXISTS") || die "the task and the marker disagree; nothing changed"
[ "$PLAN" != "done" ] || die "$TASK is already finished; nothing to seed"
hook_open() {
  local f
  for f in repo brief.md roster.json profiles.json holdout-profiles.json holdout; do
    $R test -e "$TOY/$f" || { echo "$TOY/$f missing: the toy tree comes from 1166-smoke-run.sh" >&2; return 1; }
  done
  $R "$BIN/bbp" open --mode claims --dir "$D" --task "$TASK" --repo "$TOY/repo" \
    --brief "$TOY/brief.md" --roster "$TOY/roster.json" --profiles "$TOY/profiles.json" \
    --holdout-profiles "$TOY/holdout-profiles.json" --holdout-root "$TOY/holdout" >&2
}
hook_assign() { $R "$BIN/bbp" assign --dir "$D" --task "$TASK" --role "$1" --principal "$1" --vendor local >&2; }
hook_seed_a2() {
  local brief out
  brief=$($R "$BIN/bbp" card --dir "$D" --task "$TASK" | jq -er .brief) || return 1
  out=$(bash "$HERE/1166-seed-inbox.sh" "$D" "$TASK" "$brief" "$BIN" | grep -v '^A2 (msg .*Tap Reject') || return 1
  sed -n 's/^A2=//p' <<<"$out"
}
if [ -z "$M" ]; then
  A2=$(fixture_seed) || die "seeding failed"
  BUDGET=$($R "$BIN/bbp" claims --dir "$D" --task "$TASK" | jq -er --argjson a "$A2" '.[] | select(.id == $a) | .budget')
  M=$(jq -nc --arg t "$TASK" --argjson a "$A2" --argjson b "$BUDGET" '{task: $t, a2: $a, budget: $b, state: "seeded"}')
  hook_marker_write "$M"
fi

# ---- 2. A card on the inbox board, linked to the task, so the inbox row names it.
echo "=== 2. card"
if [ "$(jq -r .state <<<"$M")" = seeded ]; then
  CARD=$(hook_api card_add "$(jq -nc --arg t "$TASK" \
    '{title: "\($t): #1646 end-to-end approval", body: "Linked to BBP task \($t): the toy intent, seeded A2 (D253). Nano approves A2 from claude.ai."}')" \
    | jq -r '.card.number // .number // empty')
  [[ $CARD =~ ^[0-9]+$ ]] || die "card_add returned no card number"
  M=$(jq -c --argjson c "$CARD" '.card = $c | .state = "carded"' <<<"$M"); hook_marker_write "$M"
fi
if [ "$(jq -r .state <<<"$M")" = carded ]; then
  hook_api card_execution_link "$(jq -nc --argjson m "$M" \
    '{id: ($m.card | tostring), execution: $m.task, goal: $m.task, bbp_task: $m.task, attempt: "1", assignment: $m.task, generation: 1}')" \
    >/dev/null || die "card_execution_link failed"
  M=$(jq -c '.state = "linked"' <<<"$M"); hook_marker_write "$M"
fi

# ---- 3. The row Nano will see.
echo "=== 3. inbox"
ROW=$(fixture_row "$(hook_api inbox_list '{}')" "$M") || die "the inbox row is not the seeded A2"
cat <<EOF
Ready: card #$(jq -r .card <<<"$M"), $TASK, A2 (msg $(jq -r .a2 <<<"$M")), escalated 'Irreversible', rev $(jq -r .rev <<<"$ROW").
Now in claude.ai, with the inbox connector (#1645): ask Claude to run inbox_list, then inbox_act on that row with
action "approve", first with dry_run true, then the same rev without it. A stale_rev refusal means re-read, not resend.
Approving accepts the claim and adds no budget; nothing runs it ("Proposed action, not run").
Then: bash docs/projects/let-em-loose/1646-e2e-run.sh --check
EOF
