---
category: Changed
changelog: Builders run claude-agent-acp, which reports usage; tokens_in counts cached input too (Let Em Loose #1412, Q68).
---
## 2026-12-07 - orch: builders run claude-agent-acp and report tokens

- **Changed:** `rusty_orch builder run` launches `claude-agent-acp` (npm `@agentclientprotocol/claude-agent-acp`) instead of the deprecated `claude-code-acp` 0.16.2. The old adapter never sent `usage` with a turn, so every builder session row showed 0 tokens. Nano chose the switch on 2026-12-07 (Q68).
- **Changed:** `orch-bbp` `acp::usage_of` counts `tokens_in` as `inputTokens + cachedReadTokens + cachedWriteTokens`, so the count does not swing with the cache hit rate. A bad or overflowing cache count leaves usage unreported rather than guessed.
- **Needs:** the host to install `@agentclientprotocol/claude-agent-acp` (node 22 or later) before the next builder run. The toy-run scripts check the new binary in #2155.
- **Tests:** `usage_counts_all_input_and_refuses_a_bad_count` covers the new adapter's shape, missing and null cache counts, no usage, a negative count and overflow. The builder e2e runs its fake agent under the new name.
