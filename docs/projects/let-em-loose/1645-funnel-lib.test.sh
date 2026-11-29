#!/bin/bash
# Tests for 1645-funnel-lib.sh. Fixtures only: no tailscale, no sudo, no board, no network.
#   bash docs/projects/let-em-loose/1645-funnel-lib.test.sh
set -euo pipefail
unset CDPATH
# shellcheck source=1645-funnel-lib.sh
. "$(dirname "$0")/1645-funnel-lib.sh"

fails=0
ok() { if "$@" 2>/dev/null >/dev/null; then echo "ok   $*"; else echo "FAIL expected pass: $*"; fails=$((fails + 1)); fi; }
no() { if "$@" 2>/dev/null >/dev/null; then echo "FAIL expected refusal: $*"; fails=$((fails + 1)); else echo "ok   refused: $*"; fi; }
eq() { if [ "$1" = "$2" ]; then echo "ok   $3"; else echo "FAIL $3: got '$1', want '$2'"; fails=$((fails + 1)); fi; }

# ---- ts_name
eq "$(ts_name <<<'{"Self":{"DNSName":"baileyai.tail4aeb63.ts.net."}}')" baileyai.tail4aeb63.ts.net "ts_name strips the dot"
tsn() { ts_name <<<"$1"; }
no tsn '{"Self":{"DNSName":""}}'
no tsn '{"Self":{"DNSName":"evil.example.com."}}'
no tsn '{}'

# ---- issuer_action
W=https://baileyai.tail4aeb63.ts.net
eq "$(issuer_action "$W" <<<'MILL_BOARD_HTTP=127.0.0.1:8787')" append "absent issuer is appended"
eq "$(issuer_action "$W" <<<"MILL_BOARD_ISSUER=$W")" keep "same issuer is kept"
eq "$(issuer_action "$W" <<<"# MILL_BOARD_ISSUER=https://other")" append "commented issuer counts as absent"
ia() { issuer_action "$W" <<<"$1"; }
no ia 'MILL_BOARD_ISSUER=https://board.baileyfam.us'

# ---- funnel_paths_ok
handlers() {  # handlers EXTRA_JSON: Funnel status with every inbox path, plus EXTRA entries
  local h p
  h=$(for p in "${FUNNEL_PATHS[@]}"; do jq -n --arg p "$p" '{($p): {Proxy: ("http://127.0.0.1:8787" + $p)}}'; done | jq -s 'add')
  jq -nc --argjson h "$h" --argjson x "${1:-{\}}" '{Web: {"baileyai.tail4aeb63.ts.net:443": {Handlers: ($h + $x)}}}'
}
fp() { funnel_paths_ok <<<"$1"; }
ok fp "$(handlers)"
no fp "$(handlers '{"/": {"Proxy": "http://127.0.0.1:8787"}}')"
no fp "$(handlers '{"/mcp": {"Proxy": "http://127.0.0.1:9999/mcp"}}')"
no fp '{"Web": {}}'
no fp '{}'

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
