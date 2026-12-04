#!/usr/bin/env bash
# Refreshes the host Claude CLI's login shortly before it expires (#1412, D~lel:1412:host-refresher-spec).
#
# Run by claude-login-refresh.timer every 2 minutes. It reads only claudeAiOauth.expiresAt
# from the CLI's credentials file. With more than MARGIN seconds left it does nothing.
# Otherwise it runs one minimal `claude -p` call, which makes the CLI refresh its own token,
# and checks that expiresAt moved. The token and the file's other contents are never read,
# printed or written here. The CLI stays the file's only writer (D340).
#
# Each expiresAt gets at most MAX_ATTEMPTS calls. The count is kept in STATE_DIR, so it
# survives restarts; once spent, no more calls are made until expiresAt changes.
set -euo pipefail

CREDENTIALS="${HOME}/.claude/.credentials.json"
MARGIN="${CLAUDE_LOGIN_REFRESH_MARGIN:-600}"
MAX_ATTEMPTS="${CLAUDE_LOGIN_REFRESH_MAX_ATTEMPTS:-5}"
# systemd sets STATE_DIRECTORY from the unit's StateDirectory=.
STATE_DIR="${STATE_DIRECTORY:-${XDG_STATE_HOME:-${HOME}/.local/state}/claude-login-refresh}"
ATTEMPTS_FILE="${STATE_DIR}/attempts"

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

# Calls already made for this expiresAt: the file holds "<expiresAt> <count>". No file
# means none. A file that can't be read or parsed is not trusted: fail closed, no call.
attempts=0
if [[ -e "$ATTEMPTS_FILE" ]]; then
    state=""
    if [[ -r "$ATTEMPTS_FILE" ]]; then
        state="$(<"$ATTEMPTS_FILE")" || state=""
    fi
    if [[ ! "$state" =~ ^([0-9]+)\ ([0-9]+)$ ]]; then
        echo "untrusted state: ${ATTEMPTS_FILE} is unreadable or malformed; not calling claude (remove it to reset)"
        exit 1
    fi
    if [[ "${BASH_REMATCH[1]}" == "$before" ]]; then
        attempts=$(( 10#${BASH_REMATCH[2]} ))
    fi
fi
if (( attempts >= MAX_ATTEMPTS )); then
    echo "exhausted: ${attempts} calls made for expiresAt ${before}; not calling claude until it changes"
    exit 1
fi
attempts=$(( attempts + 1 ))
mkdir -p "$STATE_DIR"
printf '%s %s\n' "$before" "$attempts" >"${ATTEMPTS_FILE}.tmp"
mv "${ATTEMPTS_FILE}.tmp" "$ATTEMPTS_FILE"

# The CLI's own login only: no scratch config dir, no gateway, no API key.
unset CLAUDE_CONFIG_DIR ANTHROPIC_BASE_URL ANTHROPIC_AUTH_TOKEN ANTHROPIC_API_KEY
rc=0
timeout 120 claude -p ok --model haiku --tools "" --strict-mcp-config \
    --disable-slash-commands --no-session-persistence >/dev/null 2>&1 || rc=$?

after="$(expires_at)"
if [[ -n "$after" && "$after" -gt "$before" ]]; then
    rm -f "$ATTEMPTS_FILE"
    echo "refreshed: ${left}s were left; claude exit ${rc}; expiresAt ${before} -> ${after}"
    exit 0
fi
echo "not refreshed: ${left}s left; claude exit ${rc}; expiresAt ${before}; attempt ${attempts} of ${MAX_ATTEMPTS}"
exit 1
