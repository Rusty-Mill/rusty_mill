---
category: Fixed
changelog: Wheelhouse no longer shows a block made while it runs as an agent's until the next relist.
---
## 2026-12-13 - Wheelhouse settles live-created blocks

- **Fixed:** a block made by a live event kept its "agent" flag (and so the agent wording of the re-run confirm) until a reconnect. The answer to the List sent for it now settles the blocks it covered; a block made after the List was sent waits for its own.
