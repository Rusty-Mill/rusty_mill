---
category: Fixed
changelog: rusty_term_core no longer traps on wasm32-unknown-unknown: its Instant is a page-driven counter there; CI runs the web core's wasm module on a recorded stream.
---
## 2026-12-07 - Engine clock on wasm32

- **Fixed:** `rusty_term_core::time::Instant` is `std::time::Instant` on every target but `wasm32-unknown-unknown`, where `Instant::now()` panics and decoding a checkpoint trapped. There it is a counter the embedder sets (`time::set_now`; the web core exposes `mux_now`). Native behaviour and types are unchanged.
- **Added:** CI runs `rusty_mux_web.wasm` under node on a recorded stream (`web/tests/wasm_smoke.mjs`).
- **Known limitations:** without a `set_now` call the clock stands still, so sync-output never times out on its own on wasm.
