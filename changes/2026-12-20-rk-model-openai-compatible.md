---
category: Added
changelog: New rk-model crate, the rusty_key language-model port (ChatModel) with an OpenAI-compatible adapter on rp-providers.
---
## 2026-12-20 - rk-model: language-model port for rusty_key

- **Added:** `rk-model` with `ChatModel` (one model step: text and/or tool calls plus usage, with a streaming variant that forwards text deltas) and `OpenAiCompatible`, a thin adapter over `rp-providers` so the workspace keeps one OpenAI wire implementation (rusty_request + rusty_stream, no tokio, reqwest, futures or aisdk). It also exposes `embed`. Nothing uses it yet; rk-kernel, rk-agui and rk-app move onto it in cards #1896, #1898 and #1899 (parent #1312, replacing aisdk per ADR-0015).
- **Added:** `OpenAiCompatibleProvider::with_stream_usage()` in `rp-providers`, an opt-in that sends `stream_options: {"include_usage": true}` on streaming requests so streamed responses report token usage (OpenAI sends none otherwise). Off by default: existing callers, including rp-router, send the same body as before, pinned by a strict mock.
- **Known limitations:** `rk-model` depends on `rp-core` and `rp-providers`, a cross-family apps edge the layer check rejects until the owner approves it by name (see the crate README for the seam). The multi-step tool loop is not here; rk-kernel owns it. Only the OpenAI-compatible wire format is wired.
