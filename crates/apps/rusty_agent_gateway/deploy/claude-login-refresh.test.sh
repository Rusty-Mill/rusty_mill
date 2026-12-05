#!/usr/bin/env bash
# Tests claude-login-refresh.sh with a fake `claude` and synthetic credentials only.
# Run: bash claude-login-refresh.test.sh   (no network, no real login, no systemd)
set -euo pipefail

SCRIPT="$(cd "$(dirname "$0")" && pwd)/claude-login-refresh.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
export HOME="$WORK/home" STATE_DIRECTORY="$WORK/state"
CRED="$HOME/.claude/.credentials.json"
CALLS="$WORK/calls"
mkdir -p "$HOME/.claude" "$WORK/bin"
export PATH="$WORK/bin:$PATH"
FAKE_TOKEN="sk-ant-fake-not-a-real-token"
failures=0

credentials() { # credentials <seconds from now>
    printf '{"claudeAiOauth":{"accessToken":"%s","expiresAt":%s}}' \
        "$FAKE_TOKEN" "$(( ($(date +%s) + $1) * 1000 ))" >"$CRED"
}
fake_cli() { # fake_cli refresh|fail: a refreshing CLI moves expiresAt on by an hour
    cat >"$WORK/bin/claude" <<SH
#!/bin/sh
echo call >>"$CALLS"
[ "$1" = refresh ] || exit 1
python3 -I -c 'import json,sys; p=sys.argv[1]; d=json.load(open(p)); d["claudeAiOauth"]["expiresAt"]+=3600000; json.dump(d,open(p,"w"))' "$CRED"
SH
    chmod +x "$WORK/bin/claude"
}
reset() { rm -rf "$STATE_DIRECTORY" "$CALLS" "$CRED"; }
calls() { [[ -f "$CALLS" ]] && wc -l <"$CALLS" | tr -d ' ' || echo 0; }
run() { # run -> sets out, rc
    rc=0; out="$(bash "$SCRIPT" 2>&1)" || rc=$?
    if [[ "$out" == *"$FAKE_TOKEN"* ]]; then echo "FAIL: output contained the token"; failures=$((failures+1)); fi
}
check() { # check <name> <want rc> <want output prefix> <want calls>
    if [[ "$rc" == "$2" && "$out" == "$3"* && "$(calls)" == "$4" ]]; then
        echo "ok   $1"
    else
        echo "FAIL $1: rc=$rc calls=$(calls) out=$out"; failures=$((failures+1))
    fi
}

reset; fake_cli refresh; run;                       check "no login"            0 "no login"      0
reset; fake_cli refresh; echo junk >"$CRED"; run;    check "unreadable json"     0 "no login"      0
reset; fake_cli refresh; credentials 3600; run;      check "far from expiry"     0 ""              0
reset; fake_cli refresh; credentials 300; run;       check "success"             0 "refreshed"     1
[[ ! -e "$STATE_DIRECTORY/attempts" ]] && echo "ok   success clears the budget" || { echo "FAIL budget kept"; failures=$((failures+1)); }

reset; fake_cli fail; credentials 300; run;          check "no refresh"          1 "not refreshed" 1
for _ in 2 3 4 5; do run; done;                      check "five attempts"       1 "not refreshed" 5
run;                                                 check "exhausted"           1 "exhausted"     5
run;                                                 check "stays exhausted"     1 "exhausted"     5
fake_cli refresh; credentials 200; run;              check "new expiry resets"   0 "refreshed"     6

# Counter state that can't be trusted fails closed: no call.
for bad in "" "garbage" "123" "12 x" "-1 3"; do
    reset; fake_cli refresh; credentials 300; mkdir -p "$STATE_DIRECTORY"
    printf '%s' "$bad" >"$STATE_DIRECTORY/attempts"; run
    check "untrusted state '${bad}'" 1 "untrusted state" 0
done
if (( EUID != 0 )); then # root reads a mode-000 file anyway
    reset; fake_cli refresh; credentials 300; mkdir -p "$STATE_DIRECTORY"
    echo "1 1" >"$STATE_DIRECTORY/attempts"; chmod 000 "$STATE_DIRECTORY/attempts"; run
    check "unreadable state" 1 "untrusted state" 0
fi
# A valid count for an older expiry doesn't limit the new one.
reset; fake_cli refresh; credentials 300; mkdir -p "$STATE_DIRECTORY"
echo "1 5" >"$STATE_DIRECTORY/attempts"; run;       check "old expiry's count"  0 "refreshed"     1
# A state directory that can't be written stops before any call.
reset; fake_cli refresh; credentials 300; mkdir -p "$WORK/ro"; : >"$WORK/ro/state"
STATE_DIRECTORY="$WORK/ro/state" run;               check "unwritable state"    1 ""              0

# The unit must find a CLI in ~/.local/bin without inheriting a login shell's PATH (D356 item 2).
UNIT="$(dirname "$SCRIPT")/claude-login-refresh.service"
if grep -qx 'Environment=PATH=%h/.local/bin:/usr/local/bin:/usr/bin' "$UNIT"; then
    echo "ok   unit sets PATH"
else
    echo "FAIL unit sets PATH"; failures=$((failures+1))
fi

echo "$failures failure(s)"
exit $(( failures > 0 ))
