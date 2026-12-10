---
category: Changed
changelog: rusty_mux C58 (host hub) marked done: the session switcher's host groups now have GPU screenshots, dark and light.
---
## 2026-12-10 - C58 GPU screenshots

- **Changed:** added dark and light screenshots of the session switcher with several hosts under `wheelhouse --gpu` (Windows, AMD Radeon(TM) Graphics, Vulkan) to `docs/projects/term/gui-design/assets/c58/`, and marked C58 done in the mux capability list. No code changed.
- **Known limitations:** Q97 (the server's refusal for a rejected token) stays open. A successful GPU init logs nothing; it was confirmed with a temporary log line that is not committed.
