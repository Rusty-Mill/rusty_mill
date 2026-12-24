---
category: Fixed
changelog: The golden-capture harness no longer lags a recording whose ball is moving on its first frame.
---
## 2026-12-22 - Rest goldens are aligned at lag 0

- **Fixed:** the fast-start lag rule in `compare_scenario_recorded` read only the car's start speed, so a parked car with a rolling ball (`probe_ball_rest_*`) was lagged up to 3 ticks although the ball moves on frame 1 (true lag 0). A ball whose recorded position moves on the first frame now caps the lag at the ball's leading still (repeated) frames, so a repeated moving start state is still lagged (card #1762).
- **Verified:** test `a_ball_that_moves_on_the_first_frame_is_not_lagged` (red before: rest_10 lag 1); all golden bounds still pass at the true lag.
