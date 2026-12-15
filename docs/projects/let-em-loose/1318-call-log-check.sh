#!/bin/bash
# toy_call_log_ok CONFIG DIR (#1382, D1137): succeed only when CONFIG holds exactly one `lelPolicy:` mapping with
# exactly one direct child `callLog: "<abs path>"`, and that path and DIR both canonicalize and are equal. Anything
# missing, ambiguous, mis-scoped or unresolvable fails closed, with the reason on stderr. Fixture-tested in
# 1318-call-log-check.test.sh. Supports only the quoted one-line form the gateway's deploy template uses.
toy_call_log_ok() {
  local cfg=$1 dir=$2 got a b
  [ -r "$cfg" ] || { echo "cannot read $cfg" >&2; return 1; }
  [[ $dir = /* ]] || { echo "$dir is not absolute" >&2; return 1; }
  got=$(awk '
    function ind(s) { match(s, /^ */); return RLENGTH }
    /^[[:space:]]*(#|$)/ { next }
    { n = ind($0) }
    inb && n <= base { inb = 0 }
    $0 ~ /^[[:space:]]*lelPolicy:[[:space:]]*$/ { blocks++; inb = 1; base = n; child = -1; next }
    inb {
      if (child < 0) child = n
      if (n == child && $0 ~ /^[[:space:]]*callLog:/) {
        calls++
        if (match($0, /"[^"]+"[[:space:]]*$/)) val = substr($0, RSTART + 1, RLENGTH - 1)
        sub(/"[[:space:]]*$/, "", val)
      } else if ($0 ~ /callLog:/) bad = 1
    }
    END { if (blocks == 1 && calls == 1 && !bad && val != "") print val; else exit 1 }
  ' "$cfg") || { echo "$cfg: need exactly one lelPolicy block with exactly one direct callLog: \"path\"" >&2; return 1; }
  [[ $got = /* ]] || { echo "callLog '$got' is not absolute" >&2; return 1; }
  a=$(readlink -f -- "$got") && [ -n "$a" ] || { echo "cannot resolve callLog $got" >&2; return 1; }
  b=$(readlink -f -- "$dir") && [ -n "$b" ] || { echo "cannot resolve $dir" >&2; return 1; }
  [ -d "$a" ] && [ "$a" = "$b" ] || { echo "gateway callLog $a is not the directory $b" >&2; return 1; }
}
