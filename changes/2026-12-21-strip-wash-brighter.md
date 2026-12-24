---
category: Changed
changelog: The window tab strip's accent wash is brighter, so a near-neutral accent still reads as a glow.
---
## 2026-12-21 - The strip's wash is brighter

- **Changed:** the wash colour is the accent lifted 60% toward white (`WASH_LIFT`), and its peak goes from 0.5 to 0.55. Nano (2026-12-21), shown the strip on the GPU with a near-neutral accent and no visible glow: "brighter".
- **Limits:** muted labels sit on the strip with a 4.5:1 floor, which caps the peak: at a fully white wash 0.6 gives 4.43 and 0.8 gives 4.00, so 0.55 is about the most it can take. A stronger glow needs lighter label colours, a separate change.
- **Tests:** the strip's muted-text contrast test passes; the other 40 strip tests are unchanged.
