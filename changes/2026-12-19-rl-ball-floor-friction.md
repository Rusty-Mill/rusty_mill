---
category: Fixed
changelog: rb_physics_bullet gives the ball the game's floor friction, 0.2% over RocketSim's, so a sliding ball slows as the game's does (RB-PHYSICS-001-FR-162).
---
## 2026-12-19 - The ball's floor friction is the game's

- **Fixed:** a ball sliding on the floor lost 1.8956 uu/s a tick to friction where the game's loses 1.8985 (drag included in both fits; 228.0 against 227.5 uu/s^2). The port's solver reproduces RocketSim to the digit, so the gap was RocketSim's rounded 0.35, not a solver bug. The ball's friction against the arena is now 0.35 x 228.0 / 227.5. `probe_ball_fast_6500`'s ball error fell from 5.68 / 56.84 to 0.17 / 0.67 uu (mean / max), and its bound from 7.1 / 71.1 to 0.3 / 0.9. No other golden or human capture bound is exceeded.
- **Known limitations:** a rolling ball still slows 2.1%/s against the game's 3.0%/s (board #195).
