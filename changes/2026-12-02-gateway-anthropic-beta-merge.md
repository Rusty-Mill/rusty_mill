---
category: Fixed
changelog: An `ai` route that sets `anthropic-beta` now adds the caller's `anthropic-beta` features to its own instead of dropping them (#1412).
---
## 2026-12-02 - rusty_agent_gateway: `anthropic-beta` merge on `ai` routes

- **Fixed:** an `ai` route builds its provider request instead of forwarding the caller's, so a route that set `anthropic-beta` (an Anthropic subscription login needs `oauth-2025-04-20`) replaced the Claude CLI's own features, and Anthropic refused 2 of its 3 calls. Now, when the route sets the header, the caller's comma-separated features follow the route's, each once. The route's features are always kept. No other caller header passes, and a route that doesn't set `anthropic-beta` sends none of the caller's.
