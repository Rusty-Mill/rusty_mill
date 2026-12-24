---
category: Fixed
changelog: `lens run --builder-flags` reloads the shared meter after builder sessions and marks claims exhausted only when building.
---
## 2026-12-20 - Builder loop review fixes (#1848)

- **Fixed:** the run takes the meter back from the store after a builder round, so a session's call-meter charge is not overwritten; `exhausted` is marked only with `--builder-flags`.
