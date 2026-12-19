---
category: Fixed
changelog: rleval no longer claims a progress trend when the latest play session has fewer than MIN_MATCHES matches of a metric.
---
## 2026-12-19 - rleval: no trend from a thin latest session

- **Fixed:** `progress::trend` now returns `Unknown` unless the latest session has at least `MIN_MATCHES` matches of the metric, as its doc says; one match's noise no longer reads as a trend.
- **Known limitations:** none.
