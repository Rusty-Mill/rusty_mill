---
category: Changed
changelog: skillopt-model and skillopt-cli run on rusty_request and rusty_tokio instead of reqwest and tokio.
---
## 2026-12-14 - skillopt off reqwest and tokio

- **Changed:** skillopt-model's Anthropic, Azure OpenAI and OpenAI-compatible backends send requests with `rusty_request`; the 16 MiB response cap is the client's `max_response_body_len`. The `claude` and AISF subprocess backends and their timeouts use `rusty_tokio`. `skillopt-cli` is `#[rusty_tokio::main]`. No public API change.
- **Known limitations:** a timed-out HTTP call now surfaces as `rusty_request::Error::Timeout` and an oversized body as "http body exceeded the maximum allowed size" (was a `reqwest::Error` and a "cap" message).
