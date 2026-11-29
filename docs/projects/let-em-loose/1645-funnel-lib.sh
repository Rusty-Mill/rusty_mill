# shellcheck shell=bash
# Pure helpers for 1645-expose-inbox.sh. Sourced; defines functions only, no side effects.
# Every check prints why it refuses on stderr and returns 1. Tested by 1645-funnel-lib.test.sh.

# The only paths Funnel publishes: MCP, health and the OAuth routes claude.ai sign-in needs
# (rusty_oauth_server endpoints.rs PATHS; a mount also serves paths below it, which covers the
# `/mcp` aliases of the two metadata routes). The UI, /api and settings stay off the internet.
FUNNEL_PATHS=(/mcp /health /authorize /consent /token /register /revoke
  /.well-known/oauth-authorization-server /.well-known/oauth-protected-resource)

# ts_name < `tailscale status --json`: this node's MagicDNS name without the trailing dot.
ts_name() {
  local n
  n=$(jq -r '.Self.DNSName // empty') || return 1
  n=${n%.}
  [[ $n =~ ^[a-z0-9-]+\.[a-z0-9.-]+\.ts\.net$ ]] || { echo "refused: '$n' is not a ts.net name" >&2; return 1; }
  printf '%s\n' "$n"
}

# issuer_action WANT < board.env: what to do with MILL_BOARD_ISSUER.
# Prints `keep` (already WANT) or `append` (absent); refuses on any other value, which this
# script never overwrites (OAuth grants are bound to the issuer on first start).
issuer_action() {
  local want=$1 have
  have=$(sed -n 's/^MILL_BOARD_ISSUER=//p' | tail -n 1)
  if [ -z "$have" ]; then echo append; return 0; fi
  if [ "$have" = "$want" ]; then echo keep; return 0; fi
  echo "refused: board.env has MILL_BOARD_ISSUER '$have', not '$want'; left as it is" >&2
  return 1
}

# funnel_paths_ok < `tailscale funnel status --json`: Funnel serves exactly FUNNEL_PATHS on 443,
# each proxied to the same path on 127.0.0.1:8787, and nothing else on this node.
funnel_paths_ok() {
  local want got status
  status=$(cat)
  want=$(printf '%s\n' "${FUNNEL_PATHS[@]}" | jq -R . | jq -sc 'sort')
  got=$(jq -c '[.Web // {} | to_entries[] | .value.Handlers // {} | to_entries[]
          | select(.value.Proxy == ("http://127.0.0.1:8787" + .key)) | .key] | sort' <<<"$status") || return 1
  [ "$got" = "$want" ] || { echo "refused: Funnel serves $got, want $want" >&2; return 1; }
  [ "$(jq '[.Web // {} | to_entries[] | .value.Handlers // {} | length] | add // 0' <<<"$status")" = "${#FUNNEL_PATHS[@]}" ] \
    || { echo "refused: Funnel serves handlers beyond the inbox paths" >&2; return 1; }
}
