---
category: Fixed
changelog: rocket_league: a ball bounces off its speed before the tick's gravity, as the game does; the three goldens FR-163 made worse are now better than before it.
---
## 2026-12-20 - Ball bounces read the speed before gravity

- **Fixed:** the game bounces a ball at `restitution` times the speed it had before that tick's gravity; the port used the speed after it, 3.25 uu/s off on every bounce (RB-PHYSICS-001-FR-164, board #195). `probe_ball_goal` ball error 5.7 / 16.8 -> 0.05 / 0.11, `ballfuzz_218` 7.0 / 44.5 -> 0.17 / 0.33, `probe_ball_roll` max 1.0 -> 0.03 uu, and their bounds, with ceiling, wall and `ballfuzz_203`, came down. This closes the "worse goldens" left open by FR-163.
- **Known limitations:** the human capture `goal-shot-net-entry` got worse (ball 7.6 / 26.2 -> 25.4 / 113.9 uu; bound raised): its free run meets the back net 3.5 uu off and the net amplifies that; one-tick errors there stay under 0.5 uu/s. a net hit (`probe_ball_goal` tick 108) and one roll tick (`probe_ball_roll` tick 473) still differ by tens of uu/s in one tick. Cars are unchanged.
