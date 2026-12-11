---
category: Added
changelog: The window forwards Enter to an open hosted tab as its own key, separate from approve.
---
## 2026-12-11 - rusty_term gui: `TabKey::Enter`

- **Added:** `TabKey::Enter`, sent to the open hosted tab for a plain Enter (no Ctrl, Alt or Cmd). A held Enter is dropped (it toggles; repeats must not alternate). It is not an approval: the LEL tab ignores it, and a tab with nothing to open should too. The key mapping is now a plain function with a test (card #1707 slice 4b, owner's request on #2322).
- **Breaking for exhaustive matches:** `TabKey` is a public enum; a `match` on it needs an `Enter` arm. In this repo that is the LEL and Portfolio tabs, both updated here.
