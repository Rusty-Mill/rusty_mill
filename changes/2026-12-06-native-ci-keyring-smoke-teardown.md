---
category: Fixed
changelog: Make native Linux CI image smoke checks verify an unlocked keyring without racing container cleanup.
---
## 2026-12-06 - Fix the native CI image keyring smoke

- **Fixed:** Require the default Secret Service collection to exist and be unlocked. The disposable container now owns final cleanup of its temporary home.
