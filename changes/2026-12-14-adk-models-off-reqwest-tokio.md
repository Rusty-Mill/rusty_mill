---
category: Changed
changelog: adk-models' live Anthropic and Gemini models use rusty_request, and its streams are rusty_stream, instead of reqwest, futures and tokio.
---
## 2026-12-14 - adk-models off reqwest, futures and tokio

- **Changed:** `AnthropicModel` and `GeminiModel` call their APIs with `rusty_request`. `Model::generate_content_stream`, `aggregate_stream` and `MockModel` use `rusty_stream::BoxStream` instead of `futures::stream::BoxStream`, so `adk-agents` drops its `Compat` wrapper. Tests and doctests run on `rusty_tokio`.
- **Known limitations:** the live models use no overall timeout and accept replies up to 64 MiB (as before the move, bounded). A caller whose tasks run on tokio (`adk-agui`, `weather-agent`) must call `rusty_tokio::runtime::install_fallback()` before using a live model. The live models still return one response, not a native stream.
