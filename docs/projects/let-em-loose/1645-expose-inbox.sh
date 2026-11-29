#!/bin/bash
# #1645 Publish the BaileyAi inbox board to claude.ai through Tailscale Funnel (D252, D268).
# The board keeps its loopback bind; Funnel publishes only MCP, /health and the OAuth routes (FUNNEL_PATHS).
# Also reinstalls the bbp guard with `claims` (D220) and without `verify` (D213/D224 not authorised, D268), and
# mints the connector's own admin credential `lel-inbox` (the bootstrap admin token is used once, here only).
# Run from a checkout as baileyrd, after 1092-deploy.sh at the same commit:
#   bash docs/projects/let-em-loose/1645-expose-inbox.sh
# The flow and its checks are expose_run in 1645-funnel-lib.sh (tested offline): every read and refusal comes
# before the first change; a Funnel config, listener or issuer that is not exactly this script's stops it; a
# failure after the first mount removes this run's mounts. A completed rerun only re-checks.
# Never prints board.env or a token. No model is called ($0).
set -euo pipefail
unset CDPATH

REPO=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
HERE=$REPO/docs/projects/let-em-loose
STATE=/var/lib/mill-board
LEL_HOST=${LEL_HOST:-baileyai}
# shellcheck source=1092-board-lib.sh
. "$HERE/1092-board-lib.sh"
# shellcheck source=1645-funnel-lib.sh
. "$HERE/1645-funnel-lib.sh"
TOKEN_FILE=$STATE/settings/$CONNECTOR_AGENT.token

die() { echo "STOP: $*" >&2; exit 1; }
cd /
for c in jq curl tailscale ss; do command -v "$c" >/dev/null || die "$c is not installed"; done
host_check "$(hostname)" "$LEL_HOST" || die "wrong host"
sudo test -f "$STATE/board.env" || die "$STATE/board.env missing: run 1092-deploy-board.sh first"
NAME=$(tailscale status --json | ts_name) || die "no MagicDNS name for this node (enable MagicDNS and HTTPS certificates)"

# The bootstrap admin token, for the one settings_agent_add call below; never printed, never kept.
boot_token() { printf '%s' "${MB_TOKEN:-$(sudo cat "$STATE/settings/first-admin.token" 2>/dev/null || true)}"; }
api() {   # api OP JSON -> body; the token stays in a header file descriptor
  local t; t=$(boot_token); [ -n "$t" ] || { echo "no admin token: set MB_TOKEN" >&2; return 1; }
  curl -fsS -m 30 -H @<(printf 'Authorization: Bearer %s\n' "$t") -H 'Content-Type: application/json' \
    -d "$2" "http://$BOARD_ADDR/api/$1"
}

hook_ts_status()     { tailscale status --json; }
hook_funnel_status() { sudo tailscale funnel status --json; }
hook_board_env()     { sudo cat "$STATE/board.env"; }
hook_listeners()     { sudo ss -Hltn "( sport = :${BOARD_ADDR##*:} )"; }
hook_health()        { curl -fsS -m 2 "http://$BOARD_ADDR/health" >/dev/null; }
hook_guard()         { LEL_GUARD_VERIFY=0 bash "$HERE/1092-deploy-board.sh" \
                       && sudo grep -q '^case "${1-}" in inbox|human|claims) ;;' /usr/local/libexec/mill-board-bbp-guard; }
hook_issuer_append() { printf 'MILL_BOARD_ISSUER=%s\n' "$1" | sudo -u mill-board tee -a "$STATE/board.env" >/dev/null; }
hook_restart() {
  sudo systemctl restart mill-board
  for _ in $(seq 1 30); do hook_health 2>/dev/null && return 0; sleep 1; done
  sudo journalctl -u mill-board -n 30 --no-pager; return 1
}
hook_meta() { curl -fsS -m 5 -H "Host: $NAME" "http://$BOARD_ADDR/.well-known/oauth-authorization-server"; }
hook_agent_state() {   # present | absent | orphan | stale; exit 1 when either lookup fails (never a guess)
  local agents has file
  agents=$(api settings_get '{}') || return 1
  has=$(jq -er --arg a "$CONNECTOR_AGENT" 'if (.agents | type) == "array" then any(.agents[]; .actor == $a) else error end' \
    <<<"$agents") || return 1
  file=$(sudo sh -c "if test -s '$TOKEN_FILE'; then echo yes; elif test -e '$TOKEN_FILE'; then echo empty; else echo no; fi") || return 1
  case $has/$file in
    true/yes) echo present ;; false/no) echo absent ;; true/*) echo orphan ;; false/*) echo stale ;; *) return 1 ;;
  esac
}
hook_agent_add() {   # an admin-role agent (inbox_list/inbox_act need admin); its token goes to a mill-board 0600 file
  local body
  body=$(api settings_agent_add "$(jq -nc --arg a "$CONNECTOR_AGENT" '{agent: {name: $a, role: "human"}}')") || return 1
  jq -er '.token' <<<"$body" | sudo -u mill-board sh -c "umask 077; set -C; cat > '$TOKEN_FILE'"
}
hook_mount()   { sudo tailscale funnel --bg --https=443 --set-path "$1" "http://$BOARD_ADDR$1" >/dev/null; }
hook_unmount() { sudo tailscale funnel --https=443 --set-path "$1" off >/dev/null; }
hook_code() {
  local c
  for _ in 1 2 3 4 5; do c=$(curl -s -o /dev/null -m 10 -w '%{http_code}' "https://$NAME$1") && [ "$c" != 000 ] && break; sleep 2; done
  echo "$c"
}

expose_run || die "nothing this run published is left public (see above)"
cat <<EOF

Published: https://$NAME/mcp  (the UI, /api and settings stay on loopback)
Add it in claude.ai: Settings > Connectors > Add custom connector, name "LEL inbox", URL https://$NAME/mcp,
then "Sign in now" and paste the connector's own token:   sudo cat $TOKEN_FILE
That credential is the agent "$CONNECTOR_AGENT" (admin role, which inbox_list and inbox_act require). Remove or
rotate it in the board's Settings to cut the connector off. first-admin.token is bootstrap only: archive it
offline or delete it yourself; nothing here needs it again.
Done when: inbox_list on that connector answers from claude.ai, and lel_claims no longer says "verb refused".
EOF
