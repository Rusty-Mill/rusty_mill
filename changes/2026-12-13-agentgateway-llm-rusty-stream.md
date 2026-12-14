---
category: Changed
changelog: agentgateway-llm builds its streamed response body with rusty_stream and no longer depends on async-stream.
---
## 2026-12-13 - agentgateway-llm: async-stream to rusty_stream

- **Changed:** the streamed chat-completion body in `agentgateway-llm` is built with `rusty_stream::stream!` (wrapped in `rusty_stream::Compat` for `http_body_util::StreamBody`); the `async-stream` dependency is removed. No behaviour change. Card #1250.
- **Known limitations:** none.
