# RLBot wiki reverse-engineered values vs the port (card #1908)

- **Scope:** the values in [`RLBOT-V5-WIKI-ANALYSIS.md`](./RLBOT-V5-WIKI-ANALYSIS.md) §9 (the RLBot wiki's fitted and measured physics) against `crates/rb_physics_bullet` at `bc96beb6`, with the size of each difference. Soccar, Octane, 120 Hz.
- **Already covered elsewhere, not repeated:** RocketSim, Rocket Science and GDC values are in [`PHYSICS-PARITY-VS-ROCKETSIM.md`](./PHYSICS-PARITY-VS-ROCKETSIM.md); the wiki's own ✅ rows are in `RLBOT-V5-WIKI-ANALYSIS.md` §10. This note adds the **sizes** and the rows those two never compared (ball drag, turning curvature, derived angular acceleration).
- **Basis, stated plainly.** Port values are read from source (file:line below). Differences are arithmetic on those numbers. **Nothing here was measured by running the simulator or the game**, so a "difference" of a derived quantity is a difference between two formulas, not between two observed trajectories. Out of scope: fixing differences, new captures.

## Values

| Quantity | Wiki | Port (source) | Difference | Reading |
|---|---|---|---|---|
| Gravity (uu/s²) | 650 | −650 (`world.rs:641`; `wheels.rs:55`) | 0 | match |
| Ball collision radius (uu) | 91.25 | 91.25 (`body.rs:123`) | 0 | match; rest height 93.15 = `BALL_RADIUS` (`body.rs:114`) |
| Ball mass / max speed / max spin | 30 / 6000 / 6 | 30 / 6000 / 6 (`body.rs:153`, `world.rs:28,35`) | 0 | match |
| Ball restitution | 0.6 | 0.6 body value (`body.rs:328`); ball–arena contact `max(0.6, 0.3)` = 0.6 (`world.rs:56-61`) | 0 | match for the ball–arena pair |
| Ball drag | linear coefficient ≈ **0.030562** /s (fitted from terminal velocity) | `linear_damping` 0.03 applied as `v *= (1 − 0.03)^dt` (`body.rs:328`, `integrate.rs:37`), i.e. a continuous rate −ln 0.97 = **0.030459** /s | −0.000103 /s (−0.34 %) | small, see below |
| Uncapped continuous-model terminal velocity, g / k (uu/s) | 21 268.2 (= 650 / 0.030562) | 650 / 0.030459 = 21 340.0 | +71.8 (+0.34 %) | extrapolation from the drag row only, with the wiki's own assumption that the top-speed cap is removed. At 120 Hz the port's uncapped discrete recurrence `v' = 0.97^dt · v + 650·dt` (damping before gravity, `world.rs:1008-1012`) has fixed point 21 342.7, so continuous and discrete estimates differ by 2.7; `PhysicsWorld::step` caps the ball at 6000, so neither is a speed the port can reach |
| Car mass / max speed / no-boost speed | 180 / 2300 / 1410 | 180 / 2300 / 1410 (`body.rs:159`, `drive/mod.rs:316,351`) | 0 | match |
| Boost use (/s) | 33.3 | 33.3 (`drive/boost.rs:43`) | 0 | match |
| Boost accel ground / air (uu/s²) | 991.666 / 1058.333 | 2975/3 = 991.6667 / 3175/3 = 1058.3333 (`boost.rs:18,33`) | +0.0007 / 0 | rounding only |
| Brake / coast (uu/s²) | 3500 / 525 | 3500 / 3500 × 0.15 = 525 (`ground.rs:165,169`) | 0 | match |
| Jump impulse (uu/s) | 292 | 875/3 = 291.667 (`jump.rs:22`) | −0.333 (−0.11 %) | wiki rounds |
| Jump hold accel (uu/s²) / window | 1460 over 0.2 s | 4375/3 = 1458.33 over 0.2 s (`jump.rs:399,409`) | −1.67 (−0.11 %) | wiki rounds |
| Sticky force (uu/s²) | 325 for 3 airborne ticks | 0.5 × 650 = 325 base share (`wheels.rs:55,58`) | 0 | magnitude matches; the 3-tick cutoff is not compared here |
| Air throttle (uu/s²) | +66.667 fwd | 200/3 = 66.667 (`air.rs:29`) | 0 | match (−33.334 reverse not compared) |
| Angular accel max, pitch / yaw / roll (rad/s²) | 12.46 / 9.11 / 38.34 | 130 / 95 / 400 × `CAR_TORQUE_SCALE` 0.0958738 = 12.464 / 9.108 / 38.350 (`air.rs:13,25`) | +0.004 / −0.002 / +0.010 | small approximate differences; roll 38.3495 rounds to 38.35, not the wiki's 38.34, so this is not a proven rounding match |
| Max angular speed (rad/s) | 5.5 | 5.5 (`drive/mod.rs:340`) | 0 | match |

## Ball drag

The wiki fits a *linear-in-speed* coefficient to the observed terminal velocity; the port reproduces RocketSim's Bullet damping `(1 − d)^dt`. Both are exponential decay in speed, so the comparison is the rate: 0.030459 (port) against 0.030562 (wiki), 0.34 % low. Over one second from 3000 uu/s with no other force, that is about 0.3 uu/s of speed. The wiki's 0.030562 is a fit and its stated precision is unknown, so this gap may be inside the fit error. Only a long free-fall or high-speed ball capture could separate them (follow-up A).

## Turning curvature

The wiki gives a piecewise-linear curvature against forward speed at full throttle and full steer. The port has no curvature table: it has RocketSim's front-wheel steer-angle curve (`ground.rs:78`), and turning comes out of per-wheel side impulses (ADR-0016). The nearest formula is the no-slip bicycle model over the Octane wheelbase 85 uu (`ground.rs:94-95`, `drive/mod.rs:292-301`): curvature = tan(steer angle) / 85. That is the turn rate grip-limited steering *approaches*, not what the simulator produces.

| Speed (uu/s) | Wiki curvature | Bicycle model (port angles) | Difference |
|---|---|---|---|
| 0 | 0.006900 | 0.006950 | +0.72 % |
| 500 | 0.003980 | 0.003890 | −2.27 % |
| 1000 | 0.002350 | 0.002166 | −7.85 % |
| 1500 | 0.001375 | 0.001248 | −9.22 % |
| 1750 | 0.001100 | 0.001003 | −8.80 % |
| 2300 | 0.000880 | 0.000740 | −15.88 % |

The two agree at a standstill and drift apart with speed, the port's being lower (wider turns). This is a hint, not a finding: the bicycle model is not the simulator, and the wiki's table is itself piecewise-linear over the bands 0–500, 500–1000, 1000–1500, 1500–1750 and 1750–2500 uu/s. Steady turning speed (wiki: 1234 uu/s asymptote, `v = 1234 (1 − e^(−t/0.74704))`) is **not compared**: it needs a simulated full-throttle full-steer run and is a steady-state measurement (follow-up B).

## Not compared

Dropshot, Hoops, boost-pad geometry (see `PHYSICS-PARITY-VS-ROCKETSIM.md` F3), the wiki's 1.25–1.45 s second-jump window, and the reference `naive_double_jump_simulation`.

## Proposed follow-ups

These are not yet logged as questions or cards; they carry no registered identifiers (AGENTS.md "Decisions and questions"). They get numbers when Nano commits them.

- **Follow-up A, ball drag.** 0.030459 vs 0.030562 /s. Proposal: score the existing high-speed ball probes (`probe_ball_fast_*`) with each drag to see which the game prefers; only then touch `body.rs`.
- **Follow-up B, curvature and steady turn speed.** Proposal: a simulator sweep (full throttle, full steer) reporting measured curvature over a range of *initial* speeds 0–2300, kept separate from the steady-state measured speed (the 1234 asymptote, taken after the speed settles), each against the wiki, using `rb-verify`; no game needed.
