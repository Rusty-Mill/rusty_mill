---
category: Changed
changelog: Mill Board lets a connector hold 256 registered agents, up from 64.
---
## 2026-12-21 - Raise the registered-agent cap to 256

- **Changed:** a connector may hold 256 live registered agents (was 64). Slot reclaim after 7 days unused and the 30-day expiry are unchanged. Agent ids are 6 hex digits (16.7M), so collisions stay rare; nothing else was sized to 64.
- **Known limitations:** the cap is a constant, not a setting.
