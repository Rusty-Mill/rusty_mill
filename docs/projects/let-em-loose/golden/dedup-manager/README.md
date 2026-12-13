# Dedup manager stage 1: golden set (#1238)

Nano signs this set; builders never see it (`golden/**` is protected, #1236).
Every case runs `driver.py CASE` in the candidate tree. The driver builds its
files from fixed seeds, calls only `seam/run` (#1236 section 2) and prints
normalised JSON (paths relative to the scanned root, no ids or sizes) that
`want.json` must equal. Symlinks are made at run time, never committed.

| Case | Intent line |
|---|---|
| 01 exact-three-videos | identical files in three folders: one `bytes` group |
| 02 exact-renamed | same bytes, different names: one group |
| 03 same-image-bare-copy | same pixels, one copy has metadata: one `image` group, keeper is the richer copy |
| 04 same-image-both-tagged | same pixels, different metadata on both: one `image` group |
| 06 same-name-size-different-bytes | not a duplicate |
| 07 similar-photos-different-pixels | not a duplicate |
| 08 resized-reencode-no-group | v0.2, no group in stage 1 |
| 09 mkv-vs-mp4-no-group | v0.2, no group in stage 1 |
| 10 no-move-before-confirm | the scan finds the three-file group, then quarantine without `--confirm` moves nothing |
| 11 last-copy-kept | keeper-survival evidence: confirming a group leaves exactly one copy, the keeper. Not a refusal test (the seam takes only group ids); explicit refusal is tracked at the selection interface |
| 12 quarantine-restorable | exactly the non-keepers leave the root and sit in quarantine with their bytes; the rest of the root is unchanged; purge empties quarantine and leaves the whole root path-to-hash map and an outside sentinel identical |
| 13 keeper-untouched | the keeper's bytes and mtime are unchanged |
| 14 link-outside-root-not-followed | links leaving the root are not followed |
| 15 duplicate-only-outside-roots | a copy outside the scanned roots suggests no removal |
| 17 two-empty-files-no-group | empty files are not duplicates |
| 18 png-vs-bmp-no-group | same pixels, different format: no group |

Judgement calls: "approve all refused" (case 11) is tested through the seam as
"the last copy always survives", since `quarantine` only moves non-keepers. Image
fixtures are hand-built PNG/BMP (no codec dependency), so "richer metadata" means
extra `tEXt` chunks.

## Windows cases (5, 16, 19)

| Case | Intent line |
|---|---|
| 05 cross-share | the same file under a local root and a share root: one `bytes` group across both |
| 16 unc-vs-mapped | one share folder scanned as `\\host\share\...` and as its mapped drive: same groups; both names in one run still give one group of exactly the two distinct files (`a.bin`, `sub/a.bin`, counted by path inside the folder, not by names), not two aliases of one file and not four |
| 19 junction-outside-root-not-followed | a junction (symlink off Windows) leaving the root is not followed |

All fixtures are built at run time; nothing private is committed. **On Windows** set
`GOLDEN_SHARE_UNC` and `GOLDEN_SHARE_DRIVE` to the two names of one writable test
share (for example `\\lxc\share` and `Z:\`); each run makes and removes its own
subfolder, and case 19 uses `mklink /J`. **Elsewhere** the cases use Linux stand-ins (a second
root, a symlink alias for the mapped drive, a symlink), so CI can run them, but only a
Windows run proves the Windows semantics.

## Sign-off

`SIGNOFF` is absent on purpose. `bbp golden-run DIR` and `bbp freeze --golden DIR`
refuse the set (`bad_golden`) until Nano writes
`digest = "<set line of MANIFEST>"`, `signer`, `date`. Any later edit needs a new sign-off.
