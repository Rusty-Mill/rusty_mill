#!/bin/bash
# Offline regressions for golden-digest.sh on fake trees. No sudo, no real golden data. bash golden-digest-test.sh
set -uo pipefail
G=$(dirname "$(readlink -f "$0")")/golden-digest.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fail=0
export CNT=$T/cnt ROOT=$T/t10
ok()  { echo "PASS $1"; }
bad() { echo "FAIL $1"; fail=1; }
refuses() { # name, root [PATH prefix]
  local out; if out=$(PATH="${3:-$PATH}" bash "$G" "$2" 2>/dev/null); then bad "$1 (exit 0: $out)"; else [ -z "$out" ] && ok "$1" || bad "$1 (stdout: $out)"; fi
}
mk() { mkdir -p "$T/$1/a b" "$T/$1/c"; printf 1 >"$T/$1/a b/f 1"; printf 2 >"$T/$1/c/g"; printf 3 >"$T/$1/$(printf 'n\nl')"; }

mk t1; mk t2
r1=$(bash "$G" "$T/t1") && r2=$(bash "$G" "$T/t2") && [ "$r1" = "$r2" ] && [[ $r1 == "3 "* ]] && ok "whitespace and newline names: 3 files, same digest twice" || bad "whitespace and newline names ($r1 / $r2)"
printf 9 >"$T/t2/c/g"; [ "$(bash "$G" "$T/t2")" != "$r1" ] && ok "a content change changes the digest" || bad "content change"
mv "$T/t1/c/g" "$T/t1/c/h"; [ "$(bash "$G" "$T/t1")" != "$r1" ] && ok "a rename changes the digest" || bad "rename"

mkdir -p "$T/empty" "$T/onlydir/x"; : >"$T/zero"; mkdir "$T/z"; : >"$T/z/f"
refuses "missing root" "$T/nope"
refuses "empty root" "$T/empty"
refuses "root with only directories" "$T/onlydir"
refuses "root is a file" "$T/zero"
[[ $(bash "$G" "$T/z") == "1 "* ]] && ok "a zero-byte file counts" || bad "zero-byte file"
ln -s "$T/t1" "$T/linkroot"; refuses "root is a symlink" "$T/linkroot"
mk t3; ln -s /etc/hostname "$T/t3/c/link"; refuses "symlink inside" "$T/t3"
mk t4; mkfifo "$T/t4/c/pipe"; refuses "special file inside" "$T/t4"
mkdir "$T/bin"; printf '#!/bin/sh\nexit 1\n' >"$T/bin/sha256sum"; chmod +x "$T/bin/sha256sum"
mk t5; refuses "hash command fails" "$T/t5" "$T/bin:$PATH"
mkdir "$T/fbin"; printf '#!/bin/sh\nexit 1\n' >"$T/fbin/find"; chmod +x "$T/fbin/find"
mk t6; refuses "listing fails (not masked by a clean test)" "$T/t6" "$T/fbin:$PATH"
printf '#!/bin/sh\necho "SECRETNAME" >&2\nexit 1\n' >"$T/bin/sha256sum"
if PATH="$T/bin:$PATH" bash "$G" "$T/t5" 2>&1 | grep -q SECRETNAME; then bad "hash diagnostics name a path"; else ok "hash diagnostics are suppressed"; fi
printf '#!/bin/sh\n[ $# -gt 0 ] || exit 1\nexec /usr/bin/sha256sum "$@"\n' >"$T/bin/sha256sum"
mk t8; refuses "final aggregate hash fails" "$T/t8" "$T/bin:$PATH"
printf '#!/bin/sh\n[ $# -gt 0 ] || { echo not-hex; exit 0; }\nexec /usr/bin/sha256sum "$@"\n' >"$T/bin/sha256sum"
mk t9; refuses "aggregate output is not 64 hex" "$T/t9" "$T/bin:$PATH"
printf '#!/bin/bash\nn=$(cat "$CNT" 2>/dev/null || echo 0); echo $((n+1)) >"$CNT"\n[ "$n" -ge 1 ] && printf late >"$ROOT/c/late"\nexec /usr/bin/find "$@"\n' >"$T/fbin/find"
mk t10; refuses "a file appears between the passes" "$T/t10" "$T/fbin:$PATH"
mk t7; b=$(ls -d "${TMPDIR:-/tmp}"/tmp.* 2>/dev/null | wc -l); bash "$G" "$T/t7" >/dev/null; PATH="$T/bin:$PATH" bash "$G" "$T/t7" >/dev/null 2>&1; a=$(ls -d "${TMPDIR:-/tmp}"/tmp.* 2>/dev/null | wc -l); [ "$a" = "$b" ] && ok "temp dir removed on success and failure" || bad "temp dir left behind"
exit $fail
