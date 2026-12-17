---
category: Changed
changelog: A test now pins which text colours hold their contrast floor over chrome glass (card #1874).
---
## 2026-12-17 - Which text holds on glass, measured

- **Tests:** over the worst backdrop (black or white behind the glass) at the chrome glass opacity, accent text holds its 3:1 floor in dark and light, and primary text holds 4.5:1 (already tested); muted text does not hold 4.5:1 in dark. Measured in dark: muted is 2.82 at 0.85, 3.91 at 0.95 and 4.03 at 0.96, and only reaches 4.54 when fully opaque, so no opacity worth having fixes it.
- **Result:** the rule stays as it was built: glass bars carry primary text (and accent where its 3:1 floor applies); muted text stays on opaque surfaces. If the glass opacity or palette ever changes so muted holds, the test fails and says bars may use it.
- No behaviour change.
