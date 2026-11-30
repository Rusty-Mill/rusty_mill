---
category: Added
changelog: "rusty_orch: with Survey configured, `builder` admits a design builder only on a sealed seed commit whose sealed intent matches the task's brief (#1456 slice 5f)."
---
## 2026-11-30 - Design builders need a sealed baseline

- **Added:** when the lens config has a `survey` entry, `rusty_orch builder` checks every builder on a claim outside the `tests` domain before admitting it (D~lel:1456:seal-output-and-admission, D~lel:1456:admission-gate-scope). The task's pinned baseline must be a seed commit. Its seed task must still seal, recomputed with `lens seal`'s code, to that commit's tree on its parent. The task's current brief must be the sealed intent. `--base` must be the pinned baseline. A failure is `intent_unsealed` with the reason, including the added and removed intent lines.
- **Note:** a closed seed task can't be read, so the gate refuses until it is reopened; keep seed tasks open.
- **Compatibility:** without a `survey` entry nothing changes.
