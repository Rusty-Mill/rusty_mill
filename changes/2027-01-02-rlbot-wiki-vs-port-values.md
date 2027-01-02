---
category: Added
changelog: Research note comparing the RLBot wiki's reverse-engineered physics values with rb_physics_bullet, with the size of each difference (card #1908).
---
## 2027-01-02 - RLBot wiki values vs the port

- **Added:** `rusty_bullet/docs/research/RLBOT-WIKI-VS-PORT-VALUES.md`: each wiki value next to the port's value and the difference. Ball drag differs by 0.34 %; the derived turning curvature drifts from the wiki's by up to 16 % at speed.
- **Known limitations:** arithmetic on source values only; no simulator run or game capture. Curvature compares the wiki to a no-slip bicycle model, not to simulated turning.
