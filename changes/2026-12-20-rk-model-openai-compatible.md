---
category: Added
changelog: New rk-model crate, the rusty_key language-model port (ChatModel) with an OpenAI-compatible adapter on rp-providers.
---
## 2026-12-20 - rk-model: language-model port for rusty_key

- **Added:** `rk-model` with `ChatModel` (one model step: text and/or tool calls plus usage, with a streaming variant that forwards text deltas) and `OpenAiCompatible`, a thin adapter over `rp-providers` so the workspace keeps one OpenAI wire implementation (rusty_request + rusty_stream, no tokio, reqwest, futures or aisdk). It also exposes `embed`. Nothing uses it yet; rk-kernel, rk-agui and rk-app move onto it in cards #1896, #1898 and #1899 (parent #1312, replacing aisdk per ADR-0015).
- **Changed:** `rp-providers`' OpenAI-compatible adapter now sends `stream_options: {"include_usage": true}` on streaming requests, so streamed responses report token usage. Without it OpenAI sends none.
- **Known limitations:** the multi-step tool loop is not here; rk-kernel owns it. Only the OpenAI-compatible wire format is wired.
