#!/bin/bash
# #1236: file count and one tree digest of the golden set, without printing a test body or a path (D261).
#   bash golden-digest.sh ROOT      prints "<files> <sha256>"; any failure exits non-zero, prints nothing on stdout.
# Count and digest come from one inventory (a private NUL-delimited list, removed on exit). Utility diagnostics
# are discarded: they name protected files. Refuses a root or entry that is a link or special file, and an
# empty, missing or unreadable tree. Digest = sha256 of the sorted "<sha256>  <./path>" lines.
set -euo pipefail
root=${1:?usage: golden-digest.sh ROOT}
fail() { echo "golden: $1" >&2; exit 1; }
[ -d "$root" ] && [ ! -L "$root" ] || fail "the root is not a real directory"
tmp=$(mktemp -d) || fail "no private temp dir"
trap 'rm -rf "$tmp"' EXIT
cd "$root" 2>/dev/null || fail "cannot enter the root"
find . -mindepth 1 -printf '%y %p\0' >"$tmp/inv" 2>/dev/null || fail "cannot list the tree"
odd=$(sed -z -n '/^[^df] /{p;q}' "$tmp/inv" | wc -c) || fail "cannot check entry types"
[ "$odd" = 0 ] || fail "a link or special file in the tree"
sed -z -n 's/^f //p' "$tmp/inv" | LC_ALL=C sort -z >"$tmp/files" || fail "cannot sort the files"
files=$(tr -cd '\0' <"$tmp/files" | wc -c)
[ "$files" -gt 0 ] || fail "no files in the tree"
xargs -0 -r -a "$tmp/files" sha256sum >"$tmp/sums" 2>/dev/null || fail "cannot hash a file"
[ "$(wc -l <"$tmp/sums")" = "$files" ] || fail "hashed lines differ from the inventory"
echo "$files $(sha256sum <"$tmp/sums" | cut -d' ' -f1)"
