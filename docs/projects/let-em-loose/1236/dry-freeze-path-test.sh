#!/bin/bash
# Offline: the HERE lines of dry-freeze.sh find golden-digest.sh by relative, absolute and symlink invocation, and fail when it is missing.
set -uo pipefail
S=$(dirname "$(readlink -f "$0")")/dry-freeze.sh
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
fail=0; ok() { echo "PASS $1"; }; bad() { echo "FAIL $1"; fail=1; }
{ echo '#!/bin/bash'; echo 'set -euo pipefail'; sed -n '/^# HERE-BEGIN/,/^# HERE-END/p' "$S"; echo 'cd /'; echo 'echo "$HERE"'; } >"$T/x.sh"
[ "$(grep -c HERE= "$T/x.sh")" -ge 1 ] || { echo "FAIL no HERE lines found"; exit 1; }
mkdir -p "$T/real" "$T/link" "$T/empty"; mv "$T/x.sh" "$T/real/x.sh"; : >"$T/real/golden-digest.sh"
cp "$T/real/x.sh" "$T/empty/x.sh"; ln -s "$T/real/x.sh" "$T/link/x.sh"
R=$(readlink -f "$T/real")
chk() { [ "$2" = "$R" ] && ok "$1" || bad "$1 (got: $2)"; }
chk "absolute" "$(bash "$T/real/x.sh")"
chk "relative ./" "$(cd "$T/real" && bash ./x.sh)"
chk "relative ../" "$(cd "$T/link" && bash ../real/x.sh)"
chk "symlink invocation resolves to the real directory" "$(bash "$T/link/x.sh")"
chk "symlink, relative" "$(cd "$T/link" && bash x.sh)"
out=$(bash "$T/empty/x.sh" 2>&1) && bad "missing golden-digest.sh must fail" || { [[ $out == STOP* ]] && ok "missing golden-digest.sh fails with STOP" || bad "failure message ($out)"; }
# readlink failing must not fall back to the current directory (dirname "" is "."): a decoy beside the cwd must not be used.
mkdir -p "$T/fb" "$T/decoy"; : >"$T/decoy/golden-digest.sh"; cp "$T/real/x.sh" "$T/fb/x.sh"
printf '#!/bin/sh\nexit 1\n' >"$T/fb/readlink"; chmod +x "$T/fb/readlink"
out=$(cd "$T/decoy" && PATH="$T/fb:$PATH" bash "$T/fb/x.sh" 2>&1) && bad "readlink failure must fail (got: $out)" || { [[ $out == STOP* ]] && ok "readlink failure stops, no cwd fallback" || bad "readlink failure message ($out)"; }
exit $fail
