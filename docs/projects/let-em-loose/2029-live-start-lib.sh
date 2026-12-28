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

# gateway_id ADDR CFG: ADDR is the exact reviewed listening address (host:port). Prints `addr|pid|start|cfg-mtime|exe` of the
# one process listening on exactly ADDR, after checking that it was started with CFG and that CFG has not changed since.
# Any other listener on the port, or more than one process on ADDR, is refused. The fields identify the same listener later.
gateway_id() {
  local addr=$1 cfg pid start cfgm exe rows
  cfg=$(readlink -f "$2")
  [[ $addr =~ ^[0-9.]+:[0-9]+$ ]] || { echo "gateway address must be exactly host:port" >&2; return 1; }
  rows=$(ss -ltnpH "sport = :${addr##*:}" 2>/dev/null || true)
  [ "$(printf '%s\n' "$rows" | grep -c .)" = 1 ] && [ "$(printf '%s\n' "$rows" | awk '{print $4}')" = "$addr" ] \
    || { echo "exactly one listener on exactly $addr is required" >&2; return 1; }
  [ "$(printf '%s\n' "$rows" | grep -o 'pid=[0-9]*' | sort -u | wc -l)" = 1 ] || { echo "more than one process on $addr" >&2; return 1; }
  pid=$(printf '%s\n' "$rows" | grep -o 'pid=[0-9]*' | head -1 | cut -d= -f2)
  [ -n "$pid" ] && [ -r "/proc/$pid/cmdline" ] || { echo "cannot identify the gateway listening on $addr (it must run as lel)" >&2; return 1; }
  tr '\0' '\n' <"/proc/$pid/cmdline" | grep -qxF "$cfg" || { echo "gateway process $pid was not started with $cfg" >&2; return 1; }
  # Process start: /proc/PID/stat field 22 (ticks since boot, after stripping "pid (comm) ") plus the boot time.
  start=$(( $(awk '/^btime/{print $2}' /proc/stat) + $(sed 's/^.*) //' "/proc/$pid/stat" | awk '{print $20}') / $(getconf CLK_TCK) ))
  cfgm=$(stat -c %Y "$cfg")
  [ "$cfgm" -le "$start" ] || { echo "$cfg changed after the gateway started: restart it" >&2; return 1; }
  exe=$(readlink -f "/proc/$pid/exe") || { echo "cannot read the gateway executable" >&2; return 1; }
  printf '%s|%s|%s|%s|%s\n' "$addr" "$pid" "$start" "$cfgm" "$exe"
}

# pins_digest_ok PINS SHA256: the manifest itself is the one reviewed out of band, so a swapped binary cannot be
# legitimised by rewriting its manifest row.
pins_digest_ok() {
  [[ ${2:-} =~ ^[0-9a-f]{64}$ ]] && [ -f "${1:-}" ] && [ "$(sha256sum <"$1" | cut -c1-64)" = "$2" ] \
    || { echo "the pins file is not the reviewed one (digest differs from LEL_PINS_SHA256)" >&2; return 1; }
}

# final_gate REPO COMMIT PINS PINS_SHA256 TOKEN GW_BEFORE GW_NOW FILE...: run after the typed confirmation, immediately before the
# first Board or BBP write. Refuses if the reviewed commit, the clean tree, any pinned file, the pins file's form, the
# token file's form or the gateway listener differs, or if the manifest's own digest differs from the reviewed one; from pre-flight. GW_BEFORE and GW_NOW come from `gateway_id`.
final_gate() {
  local repo=$1 commit=$2 pins=$3 pins_sha=$4 token=$5 before=$6 now=$7
  shift 7
  [ "$(git -C "$repo" rev-parse HEAD 2>/dev/null)" = "$commit" ] || { echo "$repo is no longer at $commit" >&2; return 1; }
  [ -z "$(git -C "$repo" status --porcelain 2>/dev/null)" ] || { echo "$repo is no longer clean" >&2; return 1; }
  pins_digest_ok "$pins" "$pins_sha" || return 1
  verify_pins "$pins" "$@" || return 1
  token_ok "$token" || return 1
  [ -n "$before" ] && [ "$before" = "$now" ] || { echo "the gateway listener changed since pre-flight" >&2; return 1; }
}

# plan_binding PLAN_JSON: prints `id rev brief_sha256` of a dry-run plan, each checked for form. The caller keeps these in
# shell variables right after the dry run, so rewriting the file later cannot change what the operator approved.
plan_binding() {
  local id rev sha
  id=$(jq -er '.id' "${1:-}" 2>/dev/null) && rev=$(jq -er '.rev' "$1" 2>/dev/null) && sha=$(jq -er '.brief_sha256' "$1" 2>/dev/null) \
    || { echo "the dry-run plan lacks an id, revision or brief digest" >&2; return 1; }
  [[ $id =~ ^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$ && $rev =~ ^[0-9]+$ && $sha =~ ^[0-9a-f]{64}$ ]] \
    || { echo "the dry-run plan's id, revision or brief digest is malformed" >&2; return 1; }
  printf '%s %s %s\n' "$id" "$rev" "$sha"
}
