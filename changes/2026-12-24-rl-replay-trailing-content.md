---
category: Fixed
changelog: rl_replay::parse now rejects bytes appended after the content section instead of accepting them.
---
## 2026-12-24 - rl_replay: bytes after the content section are an error

- **Fixed:** `rl_replay::parse` returned `Ok` for a valid replay with garbage appended, while it already rejected leftover bytes after the header properties. It now returns the new `Error::TrailingContentData { offset, bytes }`, naming the first leftover byte. A test appends bytes to a valid file.
- **Known limitations:** this is stricter than `boxcars`, which ignores trailing bytes; the committed samples have none and still match the oracle. Chosen over documenting the leniency to match the header check; revert to leniency if real replays turn out to carry padding.
