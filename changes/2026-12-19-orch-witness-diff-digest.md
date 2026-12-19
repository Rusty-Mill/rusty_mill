---
category: Added
changelog: With `--call-log` set, rusty_orch's witness also posts a non-scoring host finding with the SHA-256 and length of the candidate diff it staged outside the jail (#1382 PR D, overlay digest part).
---
## 2026-12-19 - witness: candidate diff digest
D367 item 4, D183, C-R13. When a builder session puts a candidate, orch hashes the same staged diff it posts (taken from the sealed git dir outside the jail, #1380) and, only with `--call-log`, posts `witness: candidate diff sha256 <hex>, <n> bytes` as a `finding` with the call-log notes. Non-scoring, replay-safe (`op` per token), and a malformed digest or token id posts nothing. No candidate, nothing posted. No BBP schema change, no new flag. The exec-log digest stays gated on the audit/eBPF yes (726 §11), and the scoring counter evidence (C2c) on the witness credential (D1080).
