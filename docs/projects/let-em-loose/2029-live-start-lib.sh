#!/bin/bash
# Checks for 2029-hive-live-start.sh, sourced by it and tested by .github/scripts/test_live_start_lib.py (fake files only).
# Each function returns non-zero with a message on stderr and never prints a secret.

# Only an explicit loopback host and port: no userinfo, path, query or other host.
loopback_url() {
  [[ ${1:-} =~ ^http://(127\.0\.0\.1|localhost|\[::1\]):([0-9]{1,5})$ ]] && [ "${BASH_REMATCH[2]}" -ge 1 ] && [ "${BASH_REMATCH[2]}" -le 65535 ] \
    || { echo "board URL must be http://127.0.0.1:<port> (or localhost, [::1]) with no path or userinfo: reach other hosts by a protected tunnel" >&2; return 1; }
}

# One line of canonical token characters; anything else (quotes, spaces, extra lines) could inject curl config.
token_ok() {
  local n; [ -f "${1:-}" ] || { echo "no token file" >&2; return 1; }
  n=$(wc -l <"$1")
  [ "$n" -le 1 ] && [ "$(tr -d '\r\n' <"$1" | LC_ALL=C grep -cE '^[A-Za-z0-9._~+/=-]{16,512}$')" = 1 ] \
    || { echo "the token file is not a single canonical token line" >&2; return 1; }
}

# verify_pins MANIFEST FILE...: the manifest holds exactly one `<64 hex>  <canonical path>` line per FILE and nothing else,
# and every digest matches the file's current bytes. Paths are compared whole, never as substrings.
verify_pins() {
  local m=$1 f p want got lines=0 bad
  shift
  [ -f "$m" ] || { echo "no pins file $m" >&2; return 1; }
  bad=$(grep -vcE '^[0-9a-f]{64}  /[^[:cntrl:]]+$' "$m" || true)
  [ "$bad" = 0 ] || { echo "pins file $m has a malformed line" >&2; return 1; }
  for f in "$@"; do
    [ -f "$f" ] && [ ! -L "$f" ] || { echo "$f is not a regular file" >&2; return 1; }
    p=$(readlink -f "$f")
    [ "$(awk -v p="$p" '{ if (substr($0, 67) == p) n++ } END { print n + 0 }' "$m")" = 1 ] \
      || { echo "$p must appear exactly once in $m" >&2; return 1; }
    want=$(awk -v p="$p" 'substr($0, 67) == p { print substr($0, 1, 64) }' "$m")
    got=$(sha256sum <"$p" | cut -c1-64)
    [ "$want" = "$got" ] || { echo "$p differs from its pinned digest" >&2; return 1; }
    lines=$((lines + 1))
  done
  [ "$(wc -l <"$m")" = "$lines" ] || { echo "$m lists files other than the $lines required" >&2; return 1; }
}
