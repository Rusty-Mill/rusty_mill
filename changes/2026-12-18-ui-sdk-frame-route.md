---
category: Added
changelog: "rusty_render: `Frame::route` turns a click, key or wheel turn into a message for the target it hits (card #1855)."
---
## 2026-12-18 - UI SDK U5: input routing

- **Added:** `Frame::route(&self, &mut Focus, Input) -> Option<Msg>` with `Input` (click, key, scroll), `Key` (next, prev, activate), `Act` and `Msg { id, act }`, and `Frame::scrolls` (the visible view of each scroll box that has an id). Hosts map their own events to `Input`; the controller keeps a pure `update`.
- **Known limitations:** No tab calls it yet; the first adopter is a later slice. Wasm size delta not measured.
