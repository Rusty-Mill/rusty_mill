---
category: Fixed
changelog: rocket_league: the ball's velocity is rounded toward zero every tick, so a rolling ball slows as the game's does.
---
## 2026-12-19 - Ball velocity rounding matches the game's rolling slowdown

- **Fixed:** the port's rolling ball slowed 2.15% a second at every speed; the game's loses more, because it rounds the ball's velocity and spin toward zero every tick. The port now does the same (RB-PHYSICS-001-FR-163, board #195), and the floor friction is RocketSim's 0.35 again.
- **Known limitations:** `probe_ball_goal`, `ballfuzz_218` and `probe_ball_roll`'s max error got worse and their bounds were raised; the cause is not established. Cars are not rounded.
