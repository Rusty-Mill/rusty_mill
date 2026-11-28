---
category: Added
changelog: Let Em Loose #1319 slice 2, `lel-treegen write`, `delta` and `verify` with codec-free PNG and JPEG fixtures.
---
## 2026-11-28 - LEL #1319 lel_treegen writer, delta and verify

- **Added:** `bytes` gives file bytes as a pure function of content, block by block, so the writer streams. `image` encodes RGB PNG with stored deflate and grayscale DC-only baseline JPEG, padded to exactly the planned size; same-pixels variants differ only in metadata (PNG `tEXt`, JPEG APP1). `delta` plans 50 GB x scale of additions from its own stream: new units, new copies of existing files (groups grow or form) and new same-pixels variants; its group list is the full answer after the delta. `fsio` writes entries (never overwriting), links and unreadable permissions, and verifies a tree byte for byte. The CLI gains `write`, `delta` and `verify`, checks each manifest against its `.sha256`, writes `profile.json` at plan time, and refuses a tree and manifest directory that contain each other.
- **Known limitations:** On Windows, unreadable entries stay readable (no ACL denial) and hard links are checked by size only. The reference host is Linux (D246).
