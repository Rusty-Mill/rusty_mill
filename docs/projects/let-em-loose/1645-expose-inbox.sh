#!/bin/bash
# #1645 Publish the BaileyAi inbox board to claude.ai through Tailscale Funnel (D252, D266).
# The board keeps its loopback bind; Funnel publishes only MCP, /health and the OAuth routes (FUNNEL_PATHS).
# Also reinstalls the bbp guard with `claims` (D220) and without `verify` (D213/D224 not authorised, D266).
# Run from a checkout as baileyrd, after 1092-deploy.sh at the same commit:
#   bash docs/projects/let-em-loose/1645-expose-inbox.sh
# Every check runs before anything changes. An existing Funnel or serve config that is not exactly this
# script's, or a board.env issuer other than this node's ts.net name, stops it. A completed rerun is a no-op.
# Never prints board.env or a token. No model is called ($0).
set -euo pipefail
unset CDPATH

REPO=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
HERE=$REPO/docs/projects/let-em-loose
STATE=/var/lib/mill-board
HTTP=127.0.0.1:8787
LEL_HOST=${LEL_HOST:-baileyai}
# shellcheck source=1092-board-lib.sh
. "$HERE/1092-board-lib.sh"
# shellcheck source=1645-funnel-lib.sh
. "$HERE/1645-funnel-lib.sh"

die() { echo "STOP: $*" >&2; exit 1; }
cd /

# ---- 0. Pre-flight: read-only.
echo "=== 0. pre-flight"
for c in jq curl tailscale; do command -v "$c" >/dev/null || die "$c is not installed"; done
host_check "$(hostname)" "$LEL_HOST" || die "wrong host"
TS=$(tailscale status --json) || die "cannot read tailscale status"
[ "$(jq -r .BackendState <<<"$TS")" = Running ] || die "tailscale is not running and logged in"
NAME=$(ts_name <<<"$TS") || die "no MagicDNS name for this node (enable MagicDNS and HTTPS certificates in the tailnet)"
ISSUER=https://$NAME
SERVE=$(sudo tailscale funnel status --json) || die "cannot read the Funnel config"
if [ "$(jq '.Web // {} | length' <<<"$SERVE")" != 0 ] || [ "$(jq '.TCP // {} | length' <<<"$SERVE")" != 0 ]; then
  funnel_paths_ok <<<"$SERVE" || die "this node already serves something else; nothing changed"
  FUNNEL_DONE=1
fi
sudo test -f "$STATE/board.env" || die "$STATE/board.env missing: run 1092-deploy-board.sh first"
ACTION=$(sudo cat "$STATE/board.env" | issuer_action "$ISSUER") || die "issuer"
curl -fsS -m 2 "http://$HTTP/health" >/dev/null || die "the inbox board is not answering on $HTTP"
echo "node: $NAME   issuer: $ACTION   funnel: ${FUNNEL_DONE:+already set}"

# ---- 1. Guard with `claims`, without `verify`; the rest of 1092-deploy-board.sh's checks run again too.
echo "=== 1. guard"
LEL_GUARD_VERIFY=0 bash "$HERE/1092-deploy-board.sh"
GUARD=$(sudo cat /usr/local/libexec/mill-board-bbp-guard)
grep -q '^case "${1-}" in inbox|human|claims) ;;' <<<"$GUARD" || die "the installed guard is not inbox|human|claims"

# ---- 2. OAuth issuer, before anything is public: a published /mcp must already offer sign-in.
echo "=== 2. issuer"
if [ "$ACTION" = append ]; then
  printf 'MILL_BOARD_ISSUER=%s\n' "$ISSUER" | sudo -u mill-board tee -a "$STATE/board.env" >/dev/null
  sudo systemctl restart mill-board
  echo "set MILL_BOARD_ISSUER; restarted mill-board"
fi
for _ in $(seq 1 30); do curl -fsS -m 2 "http://$HTTP/health" >/dev/null 2>&1 && break; sleep 1; done
META=$(curl -fsS -m 5 -H "Host: $NAME" "http://$HTTP/.well-known/oauth-authorization-server") \
  || { sudo journalctl -u mill-board -n 30 --no-pager; die "no OAuth metadata on the board"; }
[ "$(jq -r .issuer <<<"$META")" = "$ISSUER" ] || die "the board's OAuth issuer is not $ISSUER"

# ---- 3. Funnel: one mount per path, each to the same path on the loopback board.
echo "=== 3. funnel"
if [ -z "${FUNNEL_DONE-}" ]; then
  for p in "${FUNNEL_PATHS[@]}"; do
    sudo tailscale funnel --bg --https=443 --set-path "$p" "http://$HTTP$p" >/dev/null
  done
fi
sudo tailscale funnel status --json | funnel_paths_ok || die "Funnel config is not the inbox paths; check 'tailscale funnel status'"

# ---- 4. Verify over the published name: health and sign-in metadata answer; the UI and /api do not.
echo "=== 4. verify"
code() { curl -s -o /dev/null -m 10 -w '%{http_code}' "$ISSUER$1"; }
for _ in $(seq 1 30); do [ "$(code /health)" = 200 ] && break; sleep 2; done
[ "$(code /health)" = 200 ] || die "$ISSUER/health does not answer (Funnel needs the tailnet's funnel attribute)"
[ "$(code /.well-known/oauth-protected-resource/mcp)" = 200 ] || die "protected-resource metadata does not answer (a 403 means Funnel did not pass the ts.net Host)"
[ "$(code /mcp)" = 401 ] || die "$ISSUER/mcp should ask for sign-in (401)"
for p in / /api/cards /settings; do
  [ "$(code "$p")" = 404 ] || die "$ISSUER$p is published; only the inbox paths should be"
done

cat <<EOF

Published: $ISSUER/mcp  (the UI, /api and settings stay on loopback)
Add it in claude.ai: Settings > Connectors > Add custom connector, name "LEL inbox", URL $ISSUER/mcp,
then "Sign in now" and paste one of this board's admin tokens (the first one is in
$STATE/settings/first-admin.token if you have not deleted it). inbox_list and inbox_act need an admin.
Done when: inbox_list on that connector answers from claude.ai, and lel_claims no longer says "verb refused".
EOF
