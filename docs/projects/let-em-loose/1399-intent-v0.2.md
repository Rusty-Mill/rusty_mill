# Dedup intent v0.2 (card #1399)

Status: text approved by Nano 2026-12-09 ("Ok on final text"); freeze completes when he OKs the `command_line` additions below, which were added after that approval in response to review. Until then they are proposed, and any later change is a new intent version. The dedup-manager repo's INTENT.md is not touched until the D265/D266 seam work lands, and the D178 line-keyed mapping file is written when `intent_revised` is applied.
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

## Frozen text (diff against 0.1.1-stage1)

```yaml
version: 0.2
storage: local drives, NAS/network shares (mounted paths), and cloud storage (OneDrive first, Google Drive later)
goal: Find and safely reclaim duplicate and near-duplicate files across local drives, NAS shares and cloud storage, with a GUI.
always:
  # replaces the "two match kinds" line
  - four match kinds: byte-identical (bytes); same image, identical pixels in any lossless format, with different or missing metadata (image); re-encoded or resized image (reencoded); same media in a different container or bitrate (media)
  - each group shows its match kind and how sure the app is
  - reencoded and media groups get a suggested keeper only above a very strict similarity bar (suggestions are rare); below it they are reported, not suggested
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

Unchanged from stage 1: interface, platform, toolchain, targets, the other `always` and `never` lines, `taste: pending`.

## command_line additions (proposed, awaiting Nano's OK)

```yaml
command_line:
  # scan: version stays 1; kind becomes one of bytes, image, reencoded, media; groups gain "confidence" (exact or a 0..1 similarity) and "likely" (true for unconfirmed cloud matches)
  - "seam/run scan --state DIR ROOT... prints the stage-1 JSON object; kind is bytes, image, reencoded or media; a group has keeper and keeper_reason only when a keeper is suggested, otherwise they are null and the group is report-only; each group has confidence and likely"
  - "ROOT may be a cloud root written onedrive:PATH; cloud files are matched on provider checksums first and downloaded only to confirm a likely match"
  - "seam/run merge --state DIR --into M --confirm ID... writes one merged file per named group into M, alongside the originals, never in place; nothing is replaced or removed; without --confirm nothing is written"
  - "seam/run quarantine and purge behave as in stage 1; quarantine refuses a group with no keeper unless it is confirmed after a merge, and refuses to remove the last copy (exit 2)"
  - "exit codes as in stage 1"
```
Replacing originals with a merged file is irreversible and has no command in v0.2: it goes only through the inbox.

## Decided already (no question for Nano)

- Scope of v0.2 and merged-file rules: Nano 2026-11-02 and 2026-12-08 (sources above).
- NAS: stays "mounted paths (mapped drive or UNC)". The protocol is the OS's job, so no SMB-specific code. Default, reversible.
- Merged-file mechanics (naming, which metadata wins per field) are implementation detail.

## Answered by Nano (2026-12-09, decision card in the project thread, tap)

1. Cloud providers: OneDrive first; Google Drive later. Provider API dependencies and credentials stay ask-first.
2. Near-duplicate strictness: very strict. Suggestions are rare; the bar is a configurable constant tuned by calibration and the new golden cases, not a number in the intent.

Both are folded into the frozen text below.

## Reopen prediction (step 2, not yet possible)

`intent_revised` is human-only and needs an open task. `affects` matches existing claims, so predicting and measuring the reopen set needs stage-1 claims from #1320. Expected: claims about match kinds, group display, reversibility and the never-lines reopen; scan speed, resume, quarantine and link-safety claims do not. Acted-on claims escalate `intent_changed` instead of reopening (CL-105). Freezing needs neither #1320 nor #1322.

## Gates still in force

Applying the revision waits on #1320 claims. Running v0.2 (card step 3), any paid call and cloud provider dependencies are ask-first. No code before Nano approves this design on the card.
