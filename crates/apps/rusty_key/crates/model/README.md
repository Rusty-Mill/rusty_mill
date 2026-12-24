# rk-model

The language-model port for rusty_key: `ChatModel` (one model step, with a
streaming variant) and `OpenAiCompatible`. It replaces aisdk (ADR-0015, card
#1312). The tool loop and policy vetting stay in `rk-kernel`.

## The one cross-family seam

`OpenAiCompatible` reuses `rusty_provider`'s OpenAI wire client rather than
carrying a second one. That is two edges the layer check
(`.github/scripts/check_workspace_layers.py`) rejects until the owner approves
them by name in `APPROVED_APP_EDGES`:

- `rk-model -> rp-core` (request/response types, the `Provider` trait)
- `rk-model -> rp-providers` (`OpenAiCompatibleProvider`)

Nothing else in rusty_key may name `rp-*`: callers see only `rk-model` types.
If the edges are refused, the fallback is extracting the OpenAI client into a
shared `libs` crate that both families depend on; `openai.rs` is the only file
that would change.
