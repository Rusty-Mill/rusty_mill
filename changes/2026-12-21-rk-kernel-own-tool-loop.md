---
category: Changed
changelog: rusty_key no longer uses aisdk. rk-kernel runs its own bounded tool loop on rk-model's ChatModel, and rk-agui, rk-app and the desktop shell move with it.
---
## 2026-12-21 - rusty_key off aisdk: rk-kernel tool loop on rk-model

- **Changed (public API):** `rk_kernel::{run_turn, stream_turn, complete}` take `M: rk_model::ChatModel` instead of aisdk's `LanguageModel + TextInputSupport + ToolCallSupport`. `Session`, `Gateway`, `acp`, `eval`, `mcp_server`, `rk-agui`'s runner and the desktop shell change their model bound the same way. `rk_app::AiSdkEmbedder` becomes `rk_app::ModelEmbedder` (wraps `rk_model::OpenAiCompatible`). `ChatModel` now requires `'static`. `rk_kernel::fake::FakeLanguageModel` implements `ChatModel`.
- **Changed:** the tool loop is owned by `rk-kernel`: call the model, run every requested tool through `ToolDispatch` (policy vetting unchanged), feed `ToolOutcome::render()` back, stop when the model asks for no tools or after `max_steps` model calls (cap hit means no final answer, so `CleanTermination` still marks the turn failed). No more `tokio::task::block_in_place` bridge, so the kernel no longer needs a multi-thread tokio runtime. Usage is summed over the steps taken, `None` only when no step reported any.
- **Changed:** a response that carries tool calls continues the turn even if it also carries text, as providers behave; the scripted fake used to end the turn on a mixed batch, and one session test was split accordingly.
- **Changed:** the CLI and the desktop shell build `rk_model::OpenAiCompatible` and install the `rusty_tokio` fallback runtime at startup (the model client runs on `rusty_request`).
- **Removed:** `aisdk` from the workspace; `rk-kernel` no longer depends on tokio or futures.
- **Known limitations:** the desktop shell's `Cargo.lock` and sources were updated but not compiled locally (no GTK in the build container); CI is the check. `reasoning_content` is not replayed on tool continuations, as with aisdk.
