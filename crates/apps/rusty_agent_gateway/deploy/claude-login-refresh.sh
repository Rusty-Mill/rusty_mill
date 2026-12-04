#!/usr/bin/env bash
# Refreshes the host Claude CLI's login shortly before it expires (#1412, D~lel:1412:host-refresher-spec).
#
# Run by claude-login-refresh.timer every 2 minutes. It reads only claudeAiOauth.expiresAt
# from the CLI's credentials file. With more than MARGIN seconds left it does nothing.
# Otherwise it runs one minimal `claude -p` call, which makes the CLI refresh its own token,
# and checks that expiresAt moved. The token and the file's other contents are never read,
# printed or written here. The CLI stays the file's only writer (D340).
set -euo pipefail

CREDENTIALS="${HOME}/.claude/.credentials.json"
MARGIN="${CLAUDE_LOGIN_REFRESH_MARGIN:-600}"

# Prints claudeAiOauth.expiresAt in epoch ms, or nothing if there is no login.
expires_at() {
    python3 -I - "$CREDENTIALS" <<'PY'
import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        value = json.load(f)["claudeAiOauth"]["expiresAt"]
except (OSError, ValueError, KeyError, TypeError):
    sys.exit(0)
if isinstance(value, int) and not isinstance(value, bool):
    print(value)
PY
}

before="$(expires_at)"
if [[ -z "$before" ]]; then
    echo "no login: no expiresAt in $CREDENTIALS; nothing to do"
    exit 0
fi

left=$(( before / 1000 - $(date +%s) ))
if (( left > MARGIN )); then
    exit 0
fi

# The CLI's own login only: no scratch config dir, no gateway, no API key.
unset CLAUDE_CONFIG_DIR ANTHROPIC_BASE_URL ANTHROPIC_AUTH_TOKEN ANTHROPIC_API_KEY
rc=0
timeout 120 claude -p ok --model haiku --tools "" --strict-mcp-config \
    --disable-slash-commands --no-session-persistence >/dev/null 2>&1 || rc=$?

after="$(expires_at)"
if [[ -n "$after" && "$after" -gt "$before" ]]; then
    echo "refreshed: ${left}s were left; claude exit ${rc}; expiresAt ${before} -> ${after}"
    exit 0
fi
echo "not refreshed: ${left}s left; claude exit ${rc}; expiresAt ${before}; retrying next tick"
exit 1
