#!/bin/bash
# #1236: file count and one tree digest of the golden set, without printing a test body or a path (D261).
#   bash golden-digest.sh ROOT      prints "<files> <sha256>"; any failure exits non-zero, prints nothing on stdout.
# Count and digest come from one inventory (a private NUL-delimited list, removed on exit). Utility diagnostics
# are discarded: they name protected files. Refuses a root or entry that is a link or special file, and an
# empty, missing or unreadable tree. The inventory is not a snapshot: the tree is listed and hashed twice and
# any difference (added, removed or changed file) is refused; a swap that is undone between the passes is not
# seen, so run it while nothing writes to the root. Digest = sha256 of the sorted "<sha256>  <./path>" lines.
set -euo pipefail
root=${1:?usage: golden-digest.sh ROOT}
fail() { echo "golden: $1" >&2; exit 1; }
[ -d "$root" ] && [ ! -L "$root" ] || fail "the root is not a real directory"
tmp=$(mktemp -d) || fail "no private temp dir"
trap 'rm -rf "$tmp"' EXIT
cd "$root" 2>/dev/null || fail "cannot enter the root"
scan() { # one pass: inventory -> $tmp/files$1 and hashes -> $tmp/sums$1
  find . -mindepth 1 -printf '%y %p\0' >"$tmp/inv$1" 2>/dev/null || fail "cannot list the tree"
  odd=$(sed -z -n '/^[^df] /{p;q}' "$tmp/inv$1" | wc -c) || fail "cannot check entry types"
  [ "$odd" = 0 ] || fail "a link or special file in the tree"
  sed -z -n 's/^f //p' "$tmp/inv$1" | LC_ALL=C sort -z >"$tmp/files$1" || fail "cannot sort the files"
  xargs -0 -r -a "$tmp/files$1" sha256sum >"$tmp/sums$1" 2>/dev/null || fail "cannot hash a file"
}
scan 1
files=$(tr -cd '\0' <"$tmp/files1" | wc -c)
[ "$files" -gt 0 ] || fail "no files in the tree"
[ "$(wc -l <"$tmp/sums1")" = "$files" ] || fail "hashed lines differ from the inventory"
scan 2
cmp -s "$tmp/inv1" "$tmp/inv2" && cmp -s "$tmp/sums1" "$tmp/sums2" || fail "the tree changed while it was read"
digest=$(sha256sum <"$tmp/sums1" | cut -d' ' -f1) || fail "cannot hash the manifest"
[[ $digest =~ ^[0-9a-f]{64}$ ]] || fail "the digest is not 64 lowercase hex digits"
echo "$files $digest"
