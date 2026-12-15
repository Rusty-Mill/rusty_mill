---
category: Added
changelog: Add the fixture-only P1A exact-head Board declaration and hold-history source model.
---
## 2026-12-15 - Board PR source model

- **Added:** typed PR identity, explicit singleton card coverage, immutable revision-fenced hold history and exact annotations on existing dependency edges, committed in the existing Board transaction. An unregistered authenticated model entry supplies bounded projections to the existing observation adapter using disposable fixtures.
- **Known limitations:** source review only; no installed route, live migration, observation, owner grants, CI receipts or queue action. Multi-card aggregation and cross-repository dependencies fail closed. Independent exact-head review and required CI remain external gates.

- **Fixed during source review:** a valid saturated history is incomplete for clearance, including after a refused new hold. Mutation responses acknowledge the committed Card snapshot without a racing post-commit read; the existing operation id reconciles duplicate delivery.

- **Fixed Windows validation:** keep all Board saturation/refusal/immutability assertions portable, restrict the POSIX adapter subprocess bridge to Unix, and exercise equivalent saturated-state CLI coverage in the existing Ubuntu Python CI lane.
