# Dedup intent v0.2 (draft, card #1399)

Status: DRAFT, not frozen. Open items answered 2026-12-09; freezing waits on Nano's OK of the text.
Base: frozen `0.1.1-stage1` (`1236/INTENT-0.1.1-stage1.draft.yaml`). The label `v0.2` is reserved by D267.
Sources: #600 comments (v0.1 full draft, stage-1 scope-down, 2026-11-02); Nano's voice case on #1399 (2026-12-08, mem_12259880dcba443ab030fce5ff54a798).

## What changes from stage 1

| Area | Stage 1 | v0.2 |
|---|---|---|
| Match kinds | bytes, image (identical pixels) | adds `reencoded` (near-duplicate image) and `media` (same media, other container or bitrate) |
| Same pixels, other lossless format (PNG vs BMP) | no group (golden case 18) | `image` group (exact pixel equality) |
| Resized re-encode, mkv vs mp4 | no group (golden cases 8, 9) | `reencoded` / `media`; suggested keeper only above the similarity bar, otherwise reported only |
| Merged file | none | offered when one copy has the better content and another the better metadata; written alongside, originals kept until confirmed |
| Storage | local drives, NAS as mounted paths | adds cloud, provider checksums first |
| Reversibility | irreversible: purge quarantine | adds irreversible: replacing originals with a merged file (always reaches the inbox) |

## Draft text (diff against 0.1.1-stage1)

```yaml
version: 0.2
goal: Find and safely reclaim duplicate and near-duplicate files across local drives, NAS shares and cloud storage, with a GUI.
always:
  # replaces the "two match kinds" line
  - four match kinds: byte-identical (bytes); same image, identical pixels in any lossless format, with different or missing metadata (image); re-encoded or resized image (reencoded); same media in a different container or bitrate (media)
  - each group shows its match kind and how sure the app is
  - reencoded and media groups get a suggested keeper only above the similarity bar; below it they are reported, not suggested
  - the keeper may be neither copy: when one copy has the better content and another the better metadata, offer a merged file (best image, best metadata) written alongside the originals; both originals are kept until Nano confirms
  - cloud files are matched on provider checksums and metadata first and downloaded only to confirm a likely match; unconfirmed cloud matches are labelled likely
never:
  - download a cloud file except to confirm a likely match
  - replace an original with a merged file without Nano's confirmation
examples:
  - beach.jpg (full EXIF, corrupted image) and "copy (2).jpg" (perfect image, no metadata) -> offer a merged file with the good image and the metadata; both originals kept until confirmed
  - a photo and a resized re-encode of it -> reencoded group; suggested only if above the bar
  - the same movie as .mkv and .mp4 -> media group
  - a PNG and a BMP with identical pixels -> one image group
reversibility:
  irreversible: purging quarantine; replacing originals with a merged file
  reversible: moving to quarantine; creating a merged file alongside the originals
```

Unchanged from stage 1: interface, platform, toolchain, command line (`seam/run` gains the new `kind` values and a `merge` subcommand, to be specified at freeze), targets, the other `always` and `never` lines, `taste: pending`.

## Decided already (no question for Nano)

- Scope of v0.2 and merged-file rules: Nano 2026-11-02 and 2026-12-08 (sources above).
- NAS: stays "mounted paths (mapped drive or UNC)". The protocol is the OS's job, so no SMB-specific code. Default, reversible.
- Merged-file mechanics (naming, which metadata wins per field) are implementation detail.

## Answered by Nano (2026-12-09, decision card in the project thread, tap)

1. Cloud providers: OneDrive first; Google Drive later. Provider API dependencies and credentials stay ask-first.
2. Near-duplicate strictness: very strict. Suggestions are rare; the bar is a configurable constant tuned by calibration and the new golden cases, not a number in the intent.

Draft text: add `storage: ... cloud (OneDrive first)` and "near-duplicates are suggested only at a very strict bar". Freeze on Nano's OK of the final text.

## Reopen prediction (step 2, not yet possible)

`intent_revised` is human-only and needs an open task. `affects` matches existing claims, so predicting and measuring the reopen set needs stage-1 claims from #1320. Expected: claims about match kinds, group display, reversibility and the never-lines reopen; scan speed, resume, quarantine and link-safety claims do not. Acted-on claims escalate `intent_changed` instead of reopening (CL-105). Freezing needs neither #1320 nor #1322.

## Gates still in force

Applying the revision waits on #1320 claims. Running v0.2 (card step 3), any paid call and cloud provider dependencies are ask-first. No code before Nano approves this design on the card.
