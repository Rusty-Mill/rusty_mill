#!/bin/bash
# Offline fixtures for toy_call_log_ok (1318-call-log-check.sh): no host, gateway or network.
#   bash docs/projects/let-em-loose/1318-call-log-check.test.sh
set -uo pipefail
. "$(dirname "$0")/1318-call-log-check.sh"
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
mkdir -p "$W/cl" "$W/other"; ln -s "$W/cl" "$W/link"
bad=0
case_() { # NAME WANT(0 ok, 1 refused) CONFIG-TEXT DIR
  printf '%s' "$3" > "$W/g.yaml"
  toy_call_log_ok "$W/g.yaml" "$4" 2>/dev/null; got=$?
  if [ "$got" = "$2" ]; then echo "ok   $1"; else echo "FAIL $1: returned $got, want $2"; bad=1; fi
}
lp() { printf 'binds:\n  - port: 1\n    listeners:\n      - routes:\n          - name: r\n            policies:\n              jwtAuth:\n                issuer: "i"\n              lelPolicy:\n                dir: "/x"\n                callLog: "%s"\n' "$1"; }
head_() { printf 'binds:\n  - port: 1\n    listeners:\n      - routes:\n          - name: r\n            policies:\n'; }
case_ "same directory"                       0 "$(lp "$W/cl")" "$W/cl"
case_ "a symlink to the same directory"      0 "$(lp "$W/link")" "$W/cl"
case_ "a different directory"                1 "$(lp "$W/other")" "$W/cl"
case_ "header plus a valid block (control)"  0 "$(head_)"$'\n'"$(printf '              lelPolicy:\n                callLog: "%s"' "$W/cl")" "$W/cl"
case_ "dotted key lookalike of the path"     1 "$(printf 'binds.listeners.routes.policies:\n  lelPolicy:\n    callLog: "%s"' "$W/cl")" "$W/cl"
case_ "callLog unset"                        1 "$(head_)"$'\n'$'              lelPolicy:\n                dir: "/x"' "$W/cl"
case_ "no lelPolicy at all"                  1 "$(head_)"$'\n'$'              jwtAuth: {}' "$W/cl"
case_ "callLog under another mapping"        1 "$(head_)"$'\n'"$(printf '              other:
                callLog: "%s"
              lelPolicy:
                dir: "/x"' "$W/cl")" "$W/cl"
case_ "lelPolicy lookalike under another map" 1 "$(printf 'x:
  lelPolicy:
    callLog: "%s"' "$W/cl")" "$W/cl"
case_ "lelPolicy lookalike beside the real one" 1 "$(lp "$W/cl")"$'
'"$(printf 'extra:
  lelPolicy:
    callLog: "%s"' "$W/other")" "$W/cl"
case_ "flow-style lelPolicy"                 1 "$(head_)"$'\n'"$(printf '              lelPolicy: { callLog: "%s" }' "$W/cl")" "$W/cl"
case_ "trailing comment after the value"     1 "$(lp "$W/cl") # note" "$W/cl"
case_ "single-quoted value"                  1 "$(head_)"$'\n'"$(printf "              lelPolicy:
                callLog: '%s'" "$W/cl")" "$W/cl"
case_ "quote inside the value"               1 "$(head_)"$'\n'"$(printf '              lelPolicy:
                callLog: "%s\"x"' "$W/cl")" "$W/cl"
case_ "callLog nested below lelPolicy child" 1 "$(head_)"$'\n'"$(printf '              lelPolicy:
                dir: "/x"
                sub:
                  callLog: "%s"' "$W/cl")" "$W/cl"
case_ "two callLog values"                   1 "$(lp "$W/cl")"$'\n'"$(printf '      callLog: "%s"' "$W/cl")" "$W/cl"
case_ "two lelPolicy blocks"                 1 "$(lp "$W/cl")"$'\n'"$(lp "$W/cl")" "$W/cl"
case_ "relative callLog"                     1 "$(lp "cl")" "$W/cl"
case_ "relative directory argument"          1 "$(lp "$W/cl")" "cl"
case_ "callLog does not resolve (no parent)" 1 "$(lp "/nonexistent-$$/a/b")" "/nonexistent-$$/a/b"
case_ "callLog names a missing directory"    1 "$(lp "$W/none")" "$W/none"
case_ "unquoted value"                       1 "$(head_)"$'\n'$'              lelPolicy:\n                callLog: /tmp/x' "$W/cl"
case_ "two routes each with a lelPolicy"     1 "$(lp "$W/cl")"$'\n'"$(printf '          - name: r2\n            policies:\n              lelPolicy:\n                callLog: "%s"' "$W/cl")" "$W/cl"
toy_call_log_ok "$W/missing.yaml" "$W/cl" 2>/dev/null && { echo "FAIL unreadable config"; bad=1; } || echo "ok   unreadable config"
exit $bad
