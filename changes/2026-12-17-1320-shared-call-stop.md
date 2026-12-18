---
category: Fixed
changelog: Apply one durable logical call ceiling to the #1320 stage-1 lens and builder launches.
---
## 2026-12-17 - Enforce the stage-1 shared stop (#1806)

- The stage scripts route both entry points through one pre-launch stop check. Failure to check the inbox, a failed lens invocation, or refused builder admission stops the script.
- The existing persisted Rust meter counts one lens request reservation or one builder session admission as one unit. The 150-unit ceiling is not a cap on provider requests inside a builder session. No stdout or completed-row count is used for admission.
- The opt-in builder charges before launch, preserving that charge across crashes. The stage uses a distinct prospective experiment key, refuses missing meter evidence, and must not be used to restart an earlier unmetered task. The old pinned binary is refused; no runtime installation or activation is included.
