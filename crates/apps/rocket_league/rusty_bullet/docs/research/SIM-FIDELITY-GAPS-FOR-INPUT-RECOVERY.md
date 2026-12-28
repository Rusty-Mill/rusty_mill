# Sim fidelity gaps that bound input recovery (card #211)

Status: measured 2026-12-24 on `main` at `9a3094975`. Read-only report: no sim, crate or fixture
changed. Feeds the input recovery design note (card #228, PR #2629, `design/INPUT-RECOVERY.md`;
not on `main` when this was written), section 4.

Question: when the port is fed a recorded car state and asked what one window of controller
input produced the next recorded state, how big is the port's own error, and how large is the
change one input makes next to that error?

Reading rule for the whole report. The separability shares in section 4 are exploratory
sensitivity evidence: the measured size of an input change next to the measured one-window error
on the recorded input. They are not calibrated recoverability. They do not show that any pair of
inputs is identifiable, and they set no acceptance threshold or method choice.

Short answer.

- Long-run drift (thousands of uu) is irrelevant to recovery; recovery re-anchors at every
  sample. The one-step error, and its four-tick version (the actual window), is what bounds it.
- On the ground and in free flight the four-tick floor is small: about 0.6 uu/s of velocity
  and 0.033 rad/s of yaw rate on the ground, and 0.0002 rad/s median in free flight.
- Boost and the three air axes: switching boost, or a 0.1 air-axis step, changes the end state by
  more than the measured four-tick error in most free-flight windows (exploratory sensitivity,
  section 4).
- Throttle and steer are varied on the ground only. A 0.1 throttle step exceeds the error in 37
  percent of human-excerpt windows and 74 to 79 percent of bot and raw windows; a 0.1 steer step in
  86 percent and 32 to 43 percent. One byte step of either rarely does. The ground floor is a
  near-constant-magnitude residual (a bias that could be calibrated out is an unverified hypothesis,
  section 2). Handbrake exceeds it only when the car
  actually slides.
- Four regimes are not usable as they are: wheels on the ball, corner and wall bounces
  (geometry contact in a window), powerslide, and anything with a car-ball contact in the window.
  Section 5 lists them with the backlog item each belongs to.
- Not measured here, and needed before #214: the effect of the replay's own state quantization
  (a capture is full precision; a replay is not), calibrated recoverability (section 6), and
  held-out validation per clip.

## 1. Method

Data (all in the repo):

| Set | Files | Windows | What it holds |
|---|---|---|---|
| Human excerpts | the 9 fixtures in `rb_capture_ingest/fixtures/human/` (the ones `human_captures.rs` gates) | 4,051 | the owner's keyboard and mouse play, 120 Hz, real input per tick |
| Human raw clips | 8 of the 10 clips in `.../human/raw/` (`hittickjump01` and `hittickjump01b` left out: steer, pitch, yaw and roll are zero throughout, so their windows are fed wrong inputs) | 48,853 | the same sessions, whole |
| Tape-bot fixtures | the 82 single-car files of the 107 in `rusty_bullet/tools/rb_tape_bot/fixtures/` (two-car files skipped) | 22,676 | scripted bot runs with analog inputs, dodges, air roll, wall rides, ball probes |

A window starts at recorded frame `i`. For each window the instrument (appendix; a scratch
example, not committed) does what `simulate_recorded_one_step` does, and a little more:

1. `snap_to_frame(f[i])` (pose, velocity, spin, boost; the drive state, such as jump and flip timers,
   carries on).
2. One step with the recorded input of frame `i` over the recorded time delta: the one-step
   prediction of `f[i+1]`. Errors: car velocity (uu/s), car spin (rad/s), car position (uu), ball
   velocity (uu/s). These are the numbers `rb-verify --self-onestep` ranks, kept for every frame
   instead of the worst 20.
3. Four steps (frame `i`'s input, `i+1`'s, ...) with no re-snap in between: the prediction of
   `f[i+4]`, the same window length as #228's four-tick window at 30 Hz. Same four errors.
   This is the actual floor for one inverse-search window, which is why it is reported next to
   the one-step number the card names.
4. For the separability question, the same four ticks are rolled out twice from the same
   snapped state with one axis overridden to value A, then value B (other inputs as recorded), and
   the distance between the two end states is taken (section 4).

Regime of a window, from its start frame only (not from the unknown input), with `up_z` the z of
the car's up vector:

| Regime | Rule |
|---|---|
| dodge | the 0.65 s after a jump rising edge while airborne (z above 30) with any stick or throttle deflection (`FLIP_TORQUE_TIME`, `drive/jump.rs`) |
| ground | z below 30 and `up_z` above 0.9 |
| wall | within about 500 to 600 uu of a side wall, back wall or the ceiling (`abs(x)` above 3,500, `abs(y)` above 4,600 or z above 1,750) and `up_z` below 0.9 (includes the curves and the ceiling) |
| air roll | otherwise, roll input above 0.5 in magnitude |
| air | otherwise |
| boost | an overlay: boost pressed with fuel in the tank, reported for ground and air |

`ball near car` means the ball is within 250 uu of the car at the window's start. These rules are
approximations written for this report (the engine's wheel contacts would be exact); the regime
counts below say how many windows each row has.

## 2. One-step and four-tick error per regime

Median / p95 (p99 where shown). Velocity in uu/s, spin in rad/s, position in uu. `v1`, `w1`,
`p1` are the one-step errors of the card; `v4`, `w4`, `p4` the four-tick window.

Human excerpts (the CI-gated fixtures):

| Regime | n | v1 | w1 | v4 (med / p95 / p99) | w4 (med / p95 / p99) | p4 |
|---|---|---|---|---|---|---|
| ground | 1,354 | 0.23 / 0.25 | 0.015 / 0.015 | 0.53 / 0.60 / 2.9 | 0.033 / 0.033 / 0.096 | 0.014 / 0.17 |
| ground, boost | 1,186 | 0.24 / 0.27 | 0.014 / 0.015 | 0.52 / 0.55 / 4.1 | 0.032 / 0.033 / 0.14 | 0.066 / 0.16 |
| air | 658 | 0.011 / 0.05 | 0 / 0.0009 | 0.029 / 0.18 / 2.4 | 0.0002 / 0.007 / 0.079 | 0.024 / 0.083 |
| air, boost | 242 | 0.009 / 0.09 | 0.0001 / 0.0004 | 0.025 / 1.2 / 12 | 0.0002 / 0.035 / 0.19 | 0.037 / 0.16 |
| air roll | 24 | 0.014 / 0.05 | 0.0008 / 0.0023 | 0.032 / 0.079 / 0.084 | 0.0007 / 0.005 / 0.006 | 0.023 / 0.055 |
| dodge | 257 | 0.009 / 0.014 | 0.0025 / 0.0026 | 0.027 / 0.039 / 0.47 | 0.0064 / 0.0067 / 0.0074 | 0.014 / 0.026 |
| wall | 330 | 0.14 / 4.3 | 0.009 / 0.11 | 0.33 / 6.9 / 20 | 0.025 / 0.17 / 0.65 | 0.061 / 0.20 |

Ball (one step): free flight 0.00 / 0.03 uu/s (n 3,994); car within 250 uu 0.001 / 3.9 (n 57).

Tape-bot fixtures (analog input, more dodges, air roll and ball contacts):

| Regime | n | v1 | w1 | v4 (med / p95 / p99) | w4 (med / p95 / p99) | p4 |
|---|---|---|---|---|---|---|
| ground | 15,425 | 0.22 / 0.27 | 0.015 / 0.015 | 0.59 / 0.67 / 2.4 | 0.033 / 0.033 / 0.073 | 0.006 / 0.032 |
| ground, boost | 1,009 | 0.24 / 0.42 | 0.015 / 0.015 | 0.53 / 1.4 / 2.5 | 0.033 / 0.033 / 0.038 | 0.014 / 0.029 |
| air | 3,286 | 0.007 / 3.1 | 0.0001 / 0.023 | 0.027 / 8.7 / 21 | 0.0002 / 0.099 / 0.41 | 0.013 / 0.21 |
| air, boost | 302 | 0.007 / 0.20 | 0.0001 / 0.003 | 0.024 / 0.89 / 1.8 | 0.0002 / 0.019 / 0.031 | 0.010 / 0.025 |
| air roll | 129 | 0.006 / 1.1 | 0.0001 / 0.081 | 0.016 / 2.3 / 3.0 | 0.0002 / 0.16 / 0.18 | 0.016 / 0.059 |
| dodge | 1,248 | 0.008 / 5.4 | 0.0001 / 0.60 | 0.025 / 22 / 71 | 0.0003 / 1.6 / 3.6 | 0.015 / 0.45 |
| wall | 1,277 | 0.29 / 2.0 | 0.015 / 0.097 | 0.75 / 3.7 / 9.1 | 0.033 / 0.31 / 0.59 | 0.023 / 0.17 |

Ball (one step): free flight 0.00 / 0.009 (n 21,980); car within 250 uu 2.1 / 7.2 (n 696), four-tick 3.9 / 15.

The human raw clips (n 48,853) agree with these rows: ground v4 0.59 / 0.74, w4 0.032 / 0.035;
air v4 0.036 / 2.6; dodge v4 0.033 / 12; wall v4 0.52 / 3.2.

What the tables say.

- **Ground has a near-constant floor, not noise.** Median one-step error is 0.23 uu/s (excerpts) and
  0.22 (bot), with 0.015 rad/s in both; raw-clip one-step figures are not reported here. Over four
  ticks the medians are 0.53 uu/s (excerpts) and 0.59 (bot and raw), and 0.033, 0.033 and 0.032
  rad/s. The p95 is close to the median (at most 0.27 uu/s per tick, 0.74 over four). The magnitude is systematic, but this appendix records only Euclidean
  residual magnitudes. A magnitude cannot show that the residual has a fixed sign and direction,
  so it does not establish a subtractable bias; it is equally consistent with a residual whose
  direction varies. `FIDELITY-SCOREBOARD.md` attributes the resting 0.2 uu/s per tick to "the
  game's resting velocity report"; that explains a resting linear velocity at best, and does not
  establish an angular-velocity bias (the 0.015 rad/s per tick figure has no stated source).
  **Unverified hypothesis:** a fixed offset exists, could be measured and subtracted by a
  recovery, and would lower the ground floor (proposed card G1, section 5). Testing it needs
  signed per-component residuals (velocity and angular velocity in the car frame, per window),
  which are not in the repo or tooling output cited here and were not produced for this note (no
  new runs). Until they exist, the raw magnitudes above are the measurement and the floor is not
  lowered by G1.
- **Free flight is nearly exact.** Median four-tick spin error 0.0002 rad/s, velocity 0.03 uu/s.
  The tails (p95 and up) come from events, not from the model of flight (section 5).
- **Dodge is good where nothing else happens**: human excerpts p95 0.039 uu/s over four ticks.
  The bot tail (p95 22): across both sets 124 of 1,505 dodge windows are above 5 uu/s, and 72 of those are one file
  (`probe_cornerin_bounce_jump2`, a dodge into a corner).
- **Boost adds no measurable error** on the ground (0.52 against 0.53) and little in the air.
- **Wall and ceiling**: p95 four-tick velocity error 3 to 7 uu/s and spin 0.14 to 0.31 rad/s, five
  to ten times the ground floor.
- **Ball**: free flight is exact to within 0.03 uu/s. A window with a car-ball contact is where the
  ball error appears (median 2.1, p95 7.2 per tick on the bot probes, 15 over four ticks).
- **The tail is made of identifiable events.** Of the 537 air windows with v4 above 2 uu/s, 366 have
  the ball within 250 uu and 175 plus 166 come from the two `wob_*` (wheels on the ball) files.
  Powerslide files head the ground tail (`probe_powerslide`, `probe_ps_slow`, `probe_ps_boost`:
  269 of the 665 ground windows above 1 uu/s).

## 3. Long-run drift against one-step error

`rb-verify --self` seeds the port at the start of a capture and feeds it the recorded input all the
way, with no re-snapping. Car and ball distance to the recording, main at `9a3094975`
(`--seed-first-frame` for the raw clips):

| Clip | Frames | Car mean / max (uu) | Ball mean / max (uu) |
|---|---|---|---|
| `hittickjump01_v2` | 10,114 | 3,567 / 11,160 | 2,156 / 8,824 |
| `curverun05` | 5,677 | 2,536 / 9,417 | 0 / 0 (untouched) |
| `clean_dodge04` | 3,925 | 2,348 / 9,892 | untouched |
| `onewheellanding06` | 5,350 | 1,527 / 4,579 | untouched |
| `groundjumpthrottle03` | 3,020 | 794 / 2,352 | untouched |
| `walldrive04` | 4,626 | 141 / 398 | untouched |
| `wall_curve02` | 6,825 | 215 / 498 | 45 / 86 |
| `goal_shot03` | 9,356 | 7 / 8 | 53 / 69 |

The card quotes about 4.5k uu for the car and 2.2k for the ball. The ball figure matches
`hittickjump01_v2` (2,156 mean); the highest car mean I reproduce is 3,567 (11,160 max), so the
4.5k figure is not reproduced here and I do not claim it. The drift spans from 7 uu to thousands
of uu depending on whether an event (a landing with spin, a hit, a wall) sits in the clip.

Why drift does not bound recovery and one-step error does:

1. Drift is the accumulation of one-step errors through chaos. The scoreboard records that a
   0.5 uu/s difference across the brake-or-drive switch at 25 uu/s costs 13 uu/s in one tick, and
   that a wall or goal-post hit amplifies. A per-tick error of 0.2 uu/s on the ground therefore
   ends in thousands of uu over a long clip once an event sits in it.
2. Recovery snaps to every sample, so each window starts from the recorded state. The
   quantity that matters is how far the prediction lands from the next recorded state after
   four ticks: 0.01 to 0.2 uu (median to p95, p4 above), not thousands.
3. The floor for telling two inputs apart in a window is therefore the four-tick re-anchored error
   in that regime (section 2), not the clip's drift.

## 4. How large is a neighbouring-input change next to the measured error?

Exploratory sensitivity evidence only. "Exceeds" below means the difference between two what-if
rollouts is larger than that window's one observed error on the recorded input. That does not
prove the two inputs are identifiable: the two end states each carry an uncertainty, and the
uncertainty balls can still overlap until the difference is above about twice a common error
radius. The residual measured on the recorded input is also not a bound for the counterfactual
rollouts, whose error is not measured. Read "separable" in this section as "exceeds one observed
error" and nothing stronger.

The calculation, for a window with the state `s_i` and recorded inputs: roll the four ticks twice
with axis `a` set to value A and then B over all four ticks, take the end states `s_A` and `s_B`,
and compare `|s_A - s_B|` on the channel the axis drives (spin for steer, pitch, yaw, roll;
velocity for throttle, boost, handbrake) with that window's actual four-tick error
(`|recorded - predicted|`, measured in step 3). The difference is counted as exceeding the error in
the window when it is larger than that error, and as exceeding it with a 3x margin when it is
larger than three times the error. The three-fold margin is a reporting cut, not a calibrated
guarantee.
The pairs: 0.5 against 0.6 (the card's example), and 0.5 against 0.5 plus one byte step (1/127,
`drive/quantize.rs`). Other inputs stay as recorded.

Worked example, steer on the ground (human excerpts, n 2,540 windows). The median difference
between steer 0.5 and 0.6 over four ticks is 0.082 rad/s of yaw rate. The ground four-tick spin
error is 0.033 rad/s (median and p95). 0.082 / 0.033 is 2.5. So in 86 percent of windows the 0.5 against 0.6 difference exceeds one
observed error, and in 15 percent it exceeds three times it. The slope is 0.082 / 0.1, about 0.82
rad/s per unit of steer, so a floor of 0.033 rad/s corresponds to a resolution of about 0.04, five
byte steps: one byte step (difference 0.007 rad/s) exceeds it in 1 percent of windows.

Share of windows where the difference exceeds the window's observed four-tick error (share with a
3x margin in brackets), by regime and pair. Exploratory sensitivity, not calibrated
recoverability; the three columns are not independent samples (section 6):

| Regime | Axis, pair | Median difference | Human excerpts | Tape-bot | Human raw |
|---|---|---|---|---|---|
| ground | steer 0.5 / 0.6 (spin) | 0.082 rad/s (excerpts) | 0.86 (0.15) | 0.32 (0.10) | 0.43 (0.10) |
| ground | steer, one byte | 0.007 | 0.01 | 0.00 | 0.01 |
| ground | throttle 0.5 / 0.6 (velocity) | 5.0 uu/s (bot) | 0.37 (0.31) | 0.79 (0.68) | 0.74 (0.65) |
| ground | throttle, one byte | 0.41 uu/s (bot) | 0.01 | 0.02 | 0.01 |
| ground | handbrake on / off | 0.28 uu/s | 0.43 (0.30) | 0.27 (0.19) | 0.32 (0.24) |
| ground, air | boost on / off | 33 uu/s air, 85 ground (bot) | 0.73 ground, 0.99 air | 0.98, 0.99 | 0.96, 1.00 |
| air | pitch 0.5 / 0.6 | 0.039 rad/s | 0.86 (0.85) | 0.70 (0.66) | 0.77 (0.76) |
| air | yaw 0.5 / 0.6 | 0.029 | 0.94 (0.94) | 0.76 (0.70) | 0.83 (0.83) |
| air | roll 0.5 / 0.6 | 0.114 | 0.95 (0.94) | 0.77 (0.73) | 0.84 (0.84) |
| air | pitch, yaw, roll, one byte | 0.002 to 0.010 | 0.85 to 0.94 | 0.62 to 0.69 | 0.75 to 0.83 |
| air roll | roll 0.5 / 0.6 | 0.114 | 1.00 (24 windows) | 0.70 | 0.91 |

Reading, per regime (whether the 0.5 against 0.6 and one-byte differences exceed one observed
error; this is not an identifiability verdict):

- **Ground steer**: exceeds for 0.1 when the car is moving (86 percent in the human excerpts, where
  it mostly is; 32 to 43 percent over the bot and raw sets, where much of the time the car stands
  or goes straight so the input has no effect); not for one byte. Apparent resolution about 0.04 (slope against the observed floor; not a
  calibrated resolution). #228 section 3 decides statuses; this suggests steer would be at best
  `bounded` near that width pending validation.
- **Ground throttle**: exceeds for 0.1 when throttle acts (the 74 to 79 percent over the bot and raw
  sets); the excerpts' 37 percent is because the owner is mostly boosting or at the speed cap,
  where throttle does nothing (an input with no effect is `unobservable`, not an error). One
  byte, not: 0.41 uu/s against 0.6 uu/s. Slope 5.0 / 0.1 = 50 uu/s per unit, floor 0.67, so the
  apparent resolution is about 0.013 or two byte steps.
- **Handbrake**: only in the windows where the car slides (27 to 43 percent), median effect 0.28
  uu/s on a 0.6 floor. Not distinguishable from a straight roll on this evidence; use the replicated flag (parser P5).
- **Boost**: exceeds by a wide margin. 33 uu/s (air) and 85 uu/s (ground) over four ticks against a 0.6 to 2.5 floor.
  The ground excerpts' 73 percent is the car at the supersonic cap, where boost does not change
  speed; again `unobservable`, not a failure. Boost amount drain is a second, independent signal.
- **Air pitch, yaw, roll** (no ball, no geometry in the window): exceeds for 0.1 (70 to 95 percent)
  and for one byte as well in most windows (62 to 94 percent), because the free-flight floor is 0.0002 rad/s
  median. The shares are below 1.0 only because of the event tail (ball, corner and wall bounces,
  section 5) and the p95 floor there (0.007 to 0.1 rad/s).
- **Dodge and air roll**: no measurable model error where nothing else happens (p95 four-tick
  spin 0.007 and 0.005 on the human excerpts). The dodge direction itself (pitch against
  yaw and roll at the press) is a discrete impulse and was not separated here (G2).
- **Wall, ceiling, ball contact**: floors of 0.17 to 0.65 rad/s and 7 to 20 uu/s (p95, p99): a
  0.1 steer step (0.08 rad/s on the ground) is below it. Mark `degraded`.

What these shares do not include: the replay's own quantization, and the limits listed in section 6. This report feeds the port the
capture's full-precision state; a replay stores a coarser one at about 30 Hz, so every floor above
is a lower bound for replays (#228, Q1059).

## 5. Gaps that would block recovery

Each row names where the evidence is and where the work is tracked. Backlog ids are
`RESEARCH-BACKLOG.md` / `FIDELITY-SCOREBOARD.md` / `PARITY-PLAN.md` items; I found no
board card numbers for them in the repo, so "proposed" means a card to be opened by the owner.

| # | Gap | Evidence in this report | Existing item | Blocks |
|---|---|---|---|---|
| 1 | Wheels on the ball | `wob_0_500`, `wob_0_200`: 341 of the 537 air windows above 2 uu/s | O014 (PARITY-PLAN workstream B) | any window with the car on the ball; throttle, steer and pitch unobservable there |
| 2 | Car-ball contact in the window | ball one-step p95 3.9 to 7.2, four-tick 15 uu/s; 366 of 537 air tail windows | O014, O020 (resting ball knife edge) | the ball side of a hit; the car side is 0.1 to 0.6 uu mean in the scoreboard's `hit_*` rows |
| 3 | Bounces on geometry: corner, wall, ceiling | `probe_corner_bounce_*`, `probe_cornerin_*` head the air, dodge and wall tails; wall four-tick p95 3 to 7 uu/s | O012, O015, O017 | any window containing a landing or a geometry hit; widen to `degraded` |
| 4 | Wall and ramp climbing | wall v4 p95 3 to 7 uu/s, w4 p95 0.14 to 0.31 rad/s | O012, O019 (gap 1 in PARITY-PLAN) | steer, throttle on a wall: `degraded` |
| 5 | Powerslide on the ground | `probe_powerslide`, `probe_ps_slow`, `probe_ps_boost`: 269 of 665 ground windows above 1 uu/s | none found in the backlog; the scoreboard says powerslides agree under 8 uu mean | handbrake and steer while sliding |
| 6 | Near-constant ground residual magnitude (about 0.22 to 0.23 uu/s, 0.015 rad/s per tick) | close in the excerpt and bot sets, p95 close to the median | scoreboard: "the game's resting velocity report" (linear velocity only; angular unexplained) | sets the ground floor and caps steer and throttle resolution; whether it is a calibratable bias is unverified (needs signed components); proposed G1 would test it |
| 7 | Dodge direction not separated | not measured here | none | pitch / yaw / roll at the dodge press (proposed G2: a rollout study of the dodge impulse versus stick) |
| 8 | Hidden drive state is not in a replay | `snap_to_frame` keeps jump and flip timers from the run, a replay has none | #228 section 2 | the windows after a jump press; needs the hypothesis beam described there |
| 9 | Two-car contact | the game itself is not repeatable once two cars touch (scoreboard) | O018 | any two-car window, bounded by the game's own spread |
| 10 | Replay state precision | not measured here | #228, Q1059 | all floors above are lower bounds for replays; measure first in #214 (proposed G3) |

What this evidence does not flag as a blocker (it does not establish recoverability): dodge and air
roll on open ground, boost, free flight, ground throttle (apparent resolution about 0.013), ground
steer (apparent resolution about 0.04), and long-run drift, which does not bound recovery.

## 6. Caveats

- Regimes are classified from geometry and the input stream with the rules in section 1; a
  misclassified window moves a few counts between rows, not the conclusions.
- Keyboard captures use `dodge_forward_from_throttle` on, tape-bot captures off
  (ADR-0070). The instrument sets it per group.
- The human sets are the owner's keyboard play: analog axes are mostly at -1, 0, 1, so
  steer 0.5 and the neighbouring pairs are what-if rollouts from real states, not observed
  inputs. The shares are properties of the state and the model, not of what the owner pressed.
- Sample independence. The three sets overlap: the human excerpts are cut from the raw clips, and
  consecutive windows start one frame apart and share three of four ticks. Window counts are not
  independent samples, and the three columns of the section 4 table are not independent replications.
  Shares carry no confidence interval here.
- Regime sample sizes are uneven (24 human air-roll windows, 257 human dodge windows, against
  thousands on the ground); a share over a small regime is weakly supported. Some tails come from one
  or two files (section 2).
- Not calibrated recoverability. An observed error on the recorded input is not a bound for the
  counterfactual rollouts. A difference above one observed error does not show identifiability;
  overlap of the uncertainty balls is only ruled out above about twice a common error radius.
- Hidden state and replay quantization. The drive state (jump and flip timers) carries on from the
  run and is not part of a replay; the replay's coarser stored state is not measured here (gap 10).
  Floors are lower bounds for replays.
- Held-out validation. Nothing here was fitted and held out per clip; a per-clip held-out validation
  of any recovery built on these numbers is still needed.
- The separability uses the window's recorded other inputs; in a real recovery they are also
  unknown, and the search over them (#228 section 2) adds ambiguity this report does not count.
- The p95 and p99 columns contain event windows, so they describe the regime including its
  worst events; the median describes the bulk. Both are shown for that reason.
- The seed for each file is its first frame (the hidden drive state is at its defaults), as in
  `rb-verify --seed-first-frame`. `snap_to_frame` overwrites the visible state every step.

## Appendix: the instrument

A scratch example, not committed. Put it at
`crates/apps/rocket_league/crates/rb_verify_cli/examples/onestep_regimes.rs` and run
`cargo run --release -p rb_verify_cli --example onestep_regimes -- human <captures>` (group
`human` or `bot`); it prints one TSV row per window and axis pair. The tables above are the
median and the p95 and p99 percentiles per regime of those columns, and the share of rows whose
difference exceeds the same window's four-tick error.

```rust
//! Scratch instrument for card #211 (not committed): one-step and 4-tick re-anchored
//! car/ball error per regime, plus 4-tick separability of neighbouring inputs.
//! usage: onestep_regimes <group:human|bot> <capture.jsonl>...   (TSV on stdout)
use rb_capture_ingest::CaptureFileSource;
use rb_domain::{ControllerInput, PhysicsFrame, PhysicsStateSource};
use rb_physics_bullet::PhysicsWorld;

fn up_z(q: &rb_domain::Quat) -> f32 { 1.0 - 2.0 * (q.x * q.x + q.y * q.y) }

fn run4(base: &PhysicsWorld, f: &[PhysicsFrame], i: usize, ov: &dyn Fn(ControllerInput) -> ControllerInput) -> PhysicsFrame {
    let mut w = base.clone();
    for j in 0..4 {
        let inp = f[i + j].cars[0].input.unwrap_or_default();
        w.set_car_input(0, ov(inp));
        w.step(f[i + j + 1].timestamp_secs - f[i + j].timestamp_secs);
    }
    w.frame()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let group = args.next().unwrap();
    println!("group\tfile\ti\tregime\tboost\tjump\tball_near\tv1\tw1\tp1\tbv1\tv4\tw4\tp4\tbv4\taxis\tdv\tdw\tdp");
    for path in args {
        let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().to_string();
        let f = CaptureFileSource::new(&path).frames().unwrap();
        if f.len() < 6 || f[0].cars.len() != 1 { continue; }
        let mut world = PhysicsWorld::from_frame(&f[0]);
        world.set_dodge_forward_from_throttle(group == "human");
        let mut dodge_until = -1.0f32;
        for i in 0..f.len() - 5 {
            let car = f[i].cars[0];
            let inp = car.input.unwrap_or_default();
            let t = f[i].timestamp_secs;
            // dodge window from the input stream: a jump rising edge while airborne with a direction
            if i > 0 {
                let prev = f[i - 1].cars[0].input.unwrap_or_default();
                let dir = inp.pitch.unwrap_or(0.0).abs().max(inp.yaw.unwrap_or(0.0).abs()).max(inp.roll.unwrap_or(0.0).abs()) > 0.1
                    || inp.throttle.abs() > 0.1;
                if inp.jump && !prev.jump && car.position.z > 30.0 && dir { dodge_until = t + 0.65; }
            }
            world.snap_to_frame(&f[i]);
            let base = world.clone();
            world.set_car_input(0, inp);
            world.step(f[i + 1].timestamp_secs - t);
            let p1 = world.frame();
            let upz = up_z(&car.rotation);
            let p = car.position;
            let surf = p.x.abs() > 3500.0 || p.y.abs() > 4600.0 || p.z > 1750.0;
            let regime = if t < dodge_until { "dodge" }
                else if p.z < 30.0 && upz > 0.9 { "ground" }
                else if surf && upz < 0.9 { "wall" }
                else if inp.roll.unwrap_or(0.0).abs() > 0.5 { "air_roll" }
                else { "air" };
            let boost = inp.boost && car.boost_amount > 0.0;
            let jump = (0..4).any(|j| f[i + j].cars[0].input.is_some_and(|x| x.jump) && (j == 0 || !f[i + j - 1].cars[0].input.is_some_and(|x| x.jump)));
            let bd = (f[i].ball.position - car.position).length();
            let ball_near = bd < 250.0;
            let r1 = &f[i + 1]; let c1 = r1.cars[0]; let pc1 = p1.cars[0];
            let p4 = run4(&base, &f, i, &|x| x);
            let r4 = &f[i + 4]; let c4 = r4.cars[0]; let pc4 = p4.cars[0];
            let head = format!("{group}\t{name}\t{i}\t{regime}\t{}\t{}\t{}\t{:.3}\t{:.4}\t{:.3}\t{:.3}\t{:.3}\t{:.4}\t{:.3}\t{:.3}",
                boost as u8, jump as u8, ball_near as u8,
                c1.velocity.distance(&pc1.velocity), c1.angular_velocity.distance(&pc1.angular_velocity), c1.position.distance(&pc1.position), r1.ball.velocity.distance(&p1.ball.velocity),
                c4.velocity.distance(&pc4.velocity), c4.angular_velocity.distance(&pc4.angular_velocity), c4.position.distance(&pc4.position), r4.ball.velocity.distance(&p4.ball.velocity));
            println!("{head}\t-\t0\t0\t0");
            // separability of neighbouring inputs over the same 4 ticks, other inputs as recorded
            let mut alts: Vec<(&str, Box<dyn Fn(ControllerInput) -> ControllerInput>, Box<dyn Fn(ControllerInput) -> ControllerInput>)> = Vec::new();
            let (lo, hi, bytestep) = (0.5f32, 0.6f32, 0.5 + 1.0 / 127.0);
            if regime == "ground" {
                alts.push(("steer_0.5_0.6", Box::new(move |mut x| { x.steer = lo; x }), Box::new(move |mut x| { x.steer = hi; x })));
                alts.push(("steer_byte", Box::new(move |mut x| { x.steer = lo; x }), Box::new(move |mut x| { x.steer = bytestep; x })));
                alts.push(("throttle_0.5_0.6", Box::new(move |mut x| { x.throttle = lo; x }), Box::new(move |mut x| { x.throttle = hi; x })));
                alts.push(("throttle_byte", Box::new(move |mut x| { x.throttle = lo; x }), Box::new(move |mut x| { x.throttle = bytestep; x })));
                alts.push(("handbrake", Box::new(|mut x| { x.handbrake = false; x }), Box::new(|mut x| { x.handbrake = true; x })));
            }
            if regime == "air" || regime == "air_roll" {
                alts.push(("pitch_0.5_0.6", Box::new(move |mut x| { x.pitch = Some(lo); x }), Box::new(move |mut x| { x.pitch = Some(hi); x })));
                alts.push(("pitch_byte", Box::new(move |mut x| { x.pitch = Some(lo); x }), Box::new(move |mut x| { x.pitch = Some(bytestep); x })));
                alts.push(("yaw_0.5_0.6", Box::new(move |mut x| { x.yaw = Some(lo); x }), Box::new(move |mut x| { x.yaw = Some(hi); x })));
                alts.push(("yaw_byte", Box::new(move |mut x| { x.yaw = Some(lo); x }), Box::new(move |mut x| { x.yaw = Some(bytestep); x })));
                alts.push(("roll_0.5_0.6", Box::new(move |mut x| { x.roll = Some(lo); x }), Box::new(move |mut x| { x.roll = Some(hi); x })));
                alts.push(("roll_byte", Box::new(move |mut x| { x.roll = Some(lo); x }), Box::new(move |mut x| { x.roll = Some(bytestep); x })));
            }
            if (regime == "ground" || regime == "air" || regime == "air_roll") && car.boost_amount > 5.0 {
                alts.push(("boost_on_off", Box::new(|mut x| { x.boost = false; x }), Box::new(|mut x| { x.boost = true; x })));
            }
            for (axis, a, b) in alts {
                let sa = run4(&base, &f, i, &*a).cars[0];
                let sb = run4(&base, &f, i, &*b).cars[0];
                println!("{head}\t{axis}\t{:.3}\t{:.4}\t{:.3}", sa.velocity.distance(&sb.velocity), sa.angular_velocity.distance(&sb.angular_velocity), sa.position.distance(&sb.position));
            }
        }
    }
}
```
