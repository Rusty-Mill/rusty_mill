---
category: Added
changelog: rl_replay decodes the content tables and every network frame, equal to boxcars on all three committed samples (parser slice P2).
---
## 2026-12-19 - Rocket League: first-party replay parser, slice P2

- **Added:** `rl_replay::Replay::decode` reads the content section's tables (levels, keyframes, objects, names, class indices, net cache) and the whole bit-packed network stream: spawns with their initial trajectory, deletions and attribute updates for every attribute type in the table (about 44 types, 300 properties), with a bit reader for the LSB-first stream, compressed ints, vectors, rotations and both quaternion encodings. Still Tier S: no external normal dependency.
- **Added:** `tests/network_oracle.rs`, a differential test that compares the tables and every frame (new, updated and deleted actors, attribute by attribute) of `42f2`, `419a` and the `rb_replay_ingest` sample with what `boxcars` decodes. `boxcars` stays a dev-dependency oracle.
- **Added:** `THIRD_PARTY_NOTICES.md` crediting boxcars (MIT) for the tables, bit encodings and payload layouts the decoder follows.
- **Changed:** errors fail closed: `Error::Network` names the frame and bit offset with a typed `Fault` (truncated stream, bad time, unknown object or stream id, missing actor or class cache, unrecognised platform, bad string). A stream that ends before `NumFrames` frames without an end marker is an error, where boxcars returns the frames read so far.
- **Changed:** replays older than 868.23.8 are still refused by `parse` with `UnsupportedVersion` (`MIN_VERSION`), before any bits are read.
- **Known limitations:** an unknown property or class in a future game patch is an error naming the stream id, not a guess; the fix is a row in `data.rs`. A deleted actor channel is forgotten at once (boxcars keeps channels below 200); the three samples decode identically. The `ReplayParser` adapter, `rb_replay_ingest` and the private-corpus run are slices P3 and P4.
