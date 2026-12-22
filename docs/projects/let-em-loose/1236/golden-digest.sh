#!/bin/bash
# #1236: file count and one tree digest of the golden set, without printing a test body (D261).
#   bash golden-digest.sh ROOT      prints "<files> <sha256>"; any failure exits non-zero, prints nothing on stdout.
# Digest = sha256 of the sorted "<sha256>  <./path>" lines. Streaming and NUL-safe (no temp file, no word splitting).
# Refuses a root or an entry that is a link, a special file, or a missing/empty tree.
set -euo pipefail
root=${1:?usage: golden-digest.sh ROOT}
die() { echo "golden: $*" >&2; exit 1; }
[ -d "$root" ] && [ ! -L "$root" ] || die "$root is not a real directory"
[ -z "$(find "$root" -mindepth 1 ! -type d ! -type f -print -quit)" ] || die "a link or special file under $root"
files=$(find "$root" -type f -printf x | wc -c)
[ "$files" -gt 0 ] || die "no files under $root"
digest=$(cd "$root" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum | sha256sum | cut -d' ' -f1)
[ ${#digest} = 64 ] || die "no digest"
echo "$files $digest"
