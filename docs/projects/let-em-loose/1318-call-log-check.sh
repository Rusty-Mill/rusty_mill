#!/bin/bash
# toy_call_log_ok CONFIG DIR (#1382, D1137): succeed only when CONFIG holds exactly one `lelPolicy:` mapping with
# exactly one direct child `callLog: "<abs path>"`, and that path and DIR both canonicalize and are equal. Anything
# missing, ambiguous, mis-scoped or unresolvable fails closed, with the reason on stderr. Fixture-tested in
# 1318-call-log-check.test.sh. Binds the key to the gateway's route-policy path, in the block form of the deploy template; refuses anything else.
toy_call_log_ok() {
  local cfg=$1 dir=$2 got a b
  [ -r "$cfg" ] || { echo "cannot read $cfg" >&2; return 1; }
  [[ $dir = /* ]] || { echo "$dir is not absolute" >&2; return 1; }
  got=$(awk '
    # Tracks the key path (list items are "-" segments) so the one callLog is bound to
    # binds.listeners.routes.policies.lelPolicy, the gateway route policy; segments are joined with / (not valid in a key), so a dotted key cannot pose as the path. Every other lelPolicy or
    # callLog text, and any value that is not exactly one double-quoted string, is refused.
    function path(   i, p) { p = ""; for (i = 1; i <= top; i++) if (k[i] != "-") p = p (p == "" ? "" : "/") k[i]; return p }
    function pop(n) { while (top > 0 && ind[top] >= n) top-- }
    /^[[:space:]]*(#|$)/ { next }
    {
      line = $0; match(line, /^ */); n = RLENGTH; rest = substr(line, n + 1)
      if (rest ~ /^- /) { pop(n); top++; ind[top] = n; k[top] = "-"; sub(/^- +/, "", rest); n = length(line) - length(rest) }
      if (rest !~ /^[A-Za-z0-9_.-]+:([[:space:]]|$)/) { if (line ~ /lelPolicy|callLog/) bad = 1; next }
      name = rest; sub(/:.*$/, "", name); val = rest; sub(/^[^:]*:[[:space:]]*/, "", val); sub(/[[:space:]]+$/, "", val)
      pop(n); here = path()
      if (name == "lelPolicy") { if (here == "binds/listeners/routes/policies" && val == "") blocks++; else bad = 1 }
      if (name == "callLog") {
        if (here == "binds/listeners/routes/policies/lelPolicy" && val ~ /^"[^"\\]+"$/) { calls++; got = substr(val, 2, length(val) - 2) } else bad = 1
      }
      top++; ind[top] = n; k[top] = name
    }
    END { if (blocks == 1 && calls == 1 && !bad) print got; else exit 1 }
  ' "$cfg") || { echo "$cfg: need exactly one binds.listeners.routes.policies.lelPolicy with exactly one direct callLog: \"path\" and no other lelPolicy or callLog text" >&2; return 1; }
  [[ $got = /* ]] || { echo "callLog '$got' is not absolute" >&2; return 1; }
  a=$(readlink -f -- "$got") && [ -n "$a" ] || { echo "cannot resolve callLog $got" >&2; return 1; }
  b=$(readlink -f -- "$dir") && [ -n "$b" ] || { echo "cannot resolve $dir" >&2; return 1; }
  [ -d "$a" ] && [ "$a" = "$b" ] || { echo "gateway callLog $a is not the directory $b" >&2; return 1; }
}
