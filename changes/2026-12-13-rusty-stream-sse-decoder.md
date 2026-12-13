---
category: Added
changelog: rusty_stream::sse, a dependency-free server-sent events decoder; rp-providers drops eventsource-stream and futures-util.
---
## 2026-12-13 - In-house SSE client decoder (#1254)

- **Added:** `rusty_stream::sse` (`events`, `Event`, `Parser`): decodes any stream of byte chunks per the WHATWG SSE rules (CR, LF and CRLF line ends, comments, multi-line `data`, `event`/`id`/`retry`, BOM, chunk and UTF-8 splits at any byte).
- **Changed:** `rp-providers` decodes provider streams with it and no longer depends on `eventsource-stream` or `futures-util`. A read error or passed deadline mid-stream now surfaces as its own `ProviderError` (it was wrapped in `Decode`).
- **Known limitations:** `adk-models`, `rusty_a2a` and `rusty-ibm-acp` still use `eventsource-stream` until M3.
