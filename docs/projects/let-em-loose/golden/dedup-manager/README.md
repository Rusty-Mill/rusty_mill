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
| 10 no-move-before-confirm | quarantine without `--confirm` moves nothing |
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

## Pending: Windows cases (need Nano's real, read-only samples)

5 cross-share, 16 UNC vs mapped drive, and the junction variant of 14. They list
absolute host-only fixture paths in MANIFEST. Add them, then re-generate MANIFEST.

## Sign-off

`SIGNOFF` is absent on purpose. `bbp golden-run DIR` and `bbp freeze --golden DIR`
refuse the set (`bad_golden`) until Nano writes
`digest = "<set line of MANIFEST>"`, `signer`, `date`. Any later edit needs a new sign-off.
