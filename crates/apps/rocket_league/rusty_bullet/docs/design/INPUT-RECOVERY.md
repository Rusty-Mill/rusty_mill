# Input recovery (r6): design note

Status: proposed, 2026-12-24 (board card #228, track r6). Research and design only: no sim
changes, no code. Board card #214 builds from this note; the
numeric pass bars in section 5 are proposals that wait on the measured floors of #211 (PR #2631,
once reviewed) and on the owner (open questions Q1 to Q6 at the end). Nothing here implies an
acceptance threshold or a method choice; capture and data execution are each separately gated.

Goal: given a recorded trajectory, recover the controller inputs that produced it, and say per
input how sure we are.

Sources used (all in this repo): `rleval/docs/replay-parser-scope.md` (P5), `rleval/docs/replay-file-format.md`,
`rb_replay_ingest/src/convert.rs`, ADR-0005 (input schema), ADR-0023 and ADR-0070 (dodge
direction), ADR-0085 (viewer), `rb_env/src/lib.rs` (stepping API), `rb_physics_bullet`
(`world.rs`, `drive/quantize.rs`), `rb_verify_cli` (`--self-onestep`),
`docs/research/FIDELITY-SCOREBOARD.md`, `rb_capture_ingest/fixtures/README.md`.
Paths below are relative to `crates/apps/rocket_league/` unless they start with `rusty_bullet/`.

## 1. What a replay holds

| Fact | Evidence |
|---|---|
| States, not inputs. Position, rotation, linear and angular velocity per car and ball, boost, at the replay's own uneven frame deltas; the pipeline resamples to a fixed grid of about 30 Hz. | `replay-file-format.md` (frame-rate normalization, section on resampling) |
| No raw input log. Throttle, steer and handbrake are replicated; jump, boost and air roll are not first-class and are inferred from the car components' `ReplicatedActive` plus kinematics. | `replay-file-format.md` ("Raw button inputs beyond what's replicated") |
| Throttle and steer arrive as one byte each (about 128 neutral). An attribute is re-sent only when it changes, so "absent this frame" means "unchanged", not "neutral". | `convert.rs` (`axis_byte_to_analog`, `player_input_to_controller_input`); format doc, carry-forward rule |
| Pitch, yaw and roll are never present in today's `rb_replay_ingest` output (`None`). A dodge shows only as a one-shot torque vector. | `convert.rs`; RB-RESEARCH-S004 update in `RESEARCH-BACKLOG.md` |
| Candidate extra hints, to be added by parser slice P5: `ReplicatedThrottle`, `ReplicatedSteer`, `ReplicatedTorqueInput`, `DodgeTorque`, jump, double-jump and dodge `ReplicatedActive`, handbrake. | `replay-parser-scope.md`, slice P5 (P5 is not started; P1 and P2 are done) |

Consequence for the method. The simulator runs at 120 Hz (`rb_env::TICK_SECS`; capture
timestamps step 0.00833 s). Between two consecutive 30 Hz samples there are four sim ticks and no
observation of the three in the middle. So the inputs of a window are constrained only through
their combined effect on the next sample. Recovered inputs are therefore a window-level
quantity (four ticks held constant), never a per-tick one, unless a replicated hint says
otherwise. Window summaries used below (the 4-tick mean, "any press in window") describe a window;
they are not proof of the exact per-tick onset or per-tick value.

What we do not know yet, and P5 must settle by reading real replays against a capture-style
truth: whether `ReplicatedTorqueInput` carries the pitch, yaw and roll stick values or only a
sign or a scaled torque, and how many frames after the press a `ReplicatedActive` flips
(Q3).

## 2. Method: windowed inverse search

For each pair of consecutive samples `(s_k, s_k+1)` on the 30 Hz grid:

1. **Re-anchor.** Snap the world to `s_k` (`PhysicsWorld::snap_to_frame`, exposed as
   `Env::snap`). Everything the replay reports is overwritten, so error from earlier windows
   does not carry over. This is exactly what `simulate_recorded_one_step` does along a
   capture.
2. **Roll out a candidate.** `Env::peek(inputs)` runs the candidate input sequence on a copy of
   the world and returns the resulting `PhysicsFrame` without changing the environment (the
   rollout costs one world clone plus four steps). One input is held for the four ticks.
3. **Score** the predicted `s_k+1` against the recorded one: car linear velocity, angular
   velocity, position and rotation, weighted by the one-step noise floor of the regime
   (section 4). The ball is added only when a car-ball contact is in the window.
4. **Search** the input space (below), keep every candidate within the noise floor of the best,
   not only the best (needed for section 3). Relative-to-best retention alone is not enough:
   the best of a bad set is still bad. Before any status is assigned, check the best
   candidate's absolute residual against the measured four-tick floor of the regime
   (section 4; provisional until #211 is cited). If no candidate fits within it, the window gets
   the outcome `unsupported_transition` for every input: no value, no interval, and not
   `identified`, `bounded` or `unobservable`. It is reported separately from `degraded`
   (modelled badly) and `conflict` (hint disagrees); it means the recorded step cannot follow
   from the previous sample under this sim, for example a splice, a dropped frame, or an
   unmodelled event.
5. **Advance** to the next window, re-anchoring again.

Hidden state is the catch. `snap_to_frame` overwrites pose, velocity, spin and boost, but
"keeps the rest of each car's drive state (jump and flip timers)". A replay carries no such
timers. A jump, a double-jump window (1.25 s, ADR-0055), or a flip in progress changes what the
same stick values do, so window k+1's search depends on the inputs chosen for window k. The
search therefore carries the drive state of the best hypothesis forward, and keeps a small beam
of hypotheses where a button is ambiguous (the cost of that beam is a tuning parameter for #214,
not decided here).

### Search space per input

Values are what the game feeds the car: every analog axis passes through an 8-bit round trip
(`drive/quantize.rs`: negative values step 1/128, positive 1/127, so +0.5 reads 0.5039 and -0.5
reads -0.5). The grid is therefore at most 256 levels per axis, and no finer.

| Input | Type | Distinguishable levels | Mostly constrained by | Regime |
|---|---|---|---|---|
| throttle | analog | 256 (byte); replicated byte as a prior | ground: forward speed change, brake or coast behaviour near 25 uu/s. Air: a small forward push (see below), absent while boosting | ground, and air (candidate) |
| steer | analog | 256; replicated byte as a prior | yaw rate and heading change | ground |
| handbrake | bool | 2 | sideways grip loss; replicated flag as a prior | ground |
| boost | bool | 2 | speed gain along the nose and boost amount drain (a burn lasts at least a tenth of a second, ADR-0052) | any |
| jump | bool | 2 (plus hold length) | vertical velocity impulse, then held-jump acceleration | ground to air |
| pitch, yaw, roll | analog | 256 each | angular velocity change; dodge torque and direction after a flip | air, dodge |

Cost. Treating the five analog axes as independent grids of 256 would be 256^5 candidates
per window; that is not feasible and not needed, because regimes switch most axes off:

- Ground (no air control): throttle, steer, handbrake, boost, jump. The air axes are not
  observable on the ground, and the search says so rather than guessing.
- Air: pitch, yaw, roll, boost, throttle and jump. Jump stays a candidate in the air while
  the mechanics it drives are available: `drive/mod.rs` calls `jump::apply_jump_hold` with
  `input.jump` every tick (hold acceleration inside the mandatory window, ended by release), and
  the airborne branch fires `jump::airborne_jump_press` on a fresh press
  (`jump_pressed && !state.was_on_ground`), which is the double jump or a dodge (and the wall jump
  when a wall is touched). So a press is enumerated as a boolean (and, with a dodge, together
  with the pitch/yaw/roll values that choose its direction) while `double_jump_available` and the
  1.25 s window (ADR-0055) allow it, and while a ground jump's hold window is still open. Past
  those, jump is `unobservable` in the air. Dropping it would make a double jump or flip
  impulse look like a large unexplained residual. Airborne throttle does act on the
  trajectory: `rb_physics_bullet/src/drive/air.rs` `apply_air_throttle` applies a central force
  `throttle * THROTTLE_AIR_ACCELERATION * mass` along the car's forward axis, with
  `THROTTLE_AIR_ACCELERATION = 200/3` uu/s^2 (about 0.56 uu/s per tick, 2.2 uu/s over a
  four-tick window at full throttle). It is applied in `drive/mod.rs` only when the car was not on
  the ground last tick and no wheel touches, and `air_throttle` zeroes it while boosting (boost
  already carries it). So throttle is a candidate dimension in the air, with two limits: it is
  masked while boost is on, and its effect is small next to the one-step floor of section 4.
  Whether it is `identified`, `bounded` or `unobservable` in a window is decided by separability
  of the candidate set, not by regime. Steer does not act in the air; it is `unobservable` there
  (ADR-0015 describes the air-control model).
- Dodge in flight: the dodge direction is a function of pitch and yaw/roll at the press
  (ADR-0013, ADR-0023); ADR-0070 makes the throttle part of the rule for keyboard
  captures only (`dodge_forward_from_throttle`).

Inside a regime, the three-dimensional analog subspace is searched coarse-to-fine (a coarse
grid, then local refinement toward the byte grid), and booleans are enumerated (2^3 at most).
A staged variant first solves each axis from the quantity that mainly drives it (yaw rate for
steer, angular velocity for the air axes, speed change for throttle and boost), then refines
jointly. Which of the two to build is a method choice for the owner (Q1); this note does not
pick one. The number of sim steps per window and its wall-clock cost have not been measured
here; #214 reports them as an output.

Regime must be detected from the state itself (wheel contact is a function of the pose,
`PhysicsWorld::wheel_contacts`), not from the unknown input, so the regime test can be made
before the search.

## 3. Confidence: identifiability per window, per input

One number per window would hide the useful fact: in a window, some inputs are pinned by the
trajectory and others are not. The output for each window and each input is:

- a **status**: `identified`, `bounded` (a range), or `unobservable`;
- the recovered **value** or **interval**, on the byte grid;
- the **evidence**: the replicated hint if one exists and whether it agrees.

Definitions, using the section 2 candidate set (all candidates within the noise floor of the
best), and only for windows whose best candidate passed the absolute fit check of section 2
step 4; otherwise the window is `unsupported_transition`:

- `identified` when the interval of that input over the set is no wider than the grid step
  tolerance of the pass bar (Q2).
- `bounded` when the set shrinks the input to an interval but not a point (steer in a gentle
  curve, throttle near zero).
- `unobservable` when the set spans the whole allowed range: the air axes on the ground, steer
  in the air, airborne throttle while boosting or when its small effect is inside the floor,
  handbrake when the car is not turning, boost with the tank at zero, any input when the window is
  a contact event the sim does not model well. `unobservable` is a property of the evidence in the
  window, not an error: a truly constant input (constant airborne steer, constant boost with an
  empty tank) can be correctly unobservable. Ambiguity is therefore reported on its own and is
  never folded into calibration or error rates.

Windows in a car-ball or car-car contact, wall climb, ceiling and similar regimes the scoreboard
lists under "Does not agree yet" are flagged `degraded`: the floor there is the model error,
not the quantization, and the interval is widened to it. A hint from the replay (section 1)
narrows the set when present; when a hint and the trajectory disagree, both are reported and
the status becomes `conflict`, which is a finding about the replay or the sim, not something to
hide.

The unit of reporting is the (window, input) pair. A single scalar is optional and derived
(for example the share of windows identified, per input), never the stored result.

## 4. Bounds: what one-step error lets us tell apart

Two candidate inputs can be told apart in a window only if the predicted samples they produce
differ by more than the one-step model error of that regime. The floor is the one-step error,
not the long-run drift: the search re-anchors at every sample, so drift never accumulates
(the full-run drift for the committed fixtures is large, about 4.5k uu for cars and 2.2k uu for
the ball over long replays, per card #211, but is irrelevant to this method; the one-step error
is what bounds it).

Numbers available today, from `FIDELITY-SCOREBOARD.md` (2026-10-08, tape-bot captures, 96
tapes): systematic one-step bias per regime under 0.02 rad/s in spin and under 0.4 uu/s per
tick in velocity, touchdown median 0.2 to 0.7 uu/s over four ticks. The remaining error is
events (bounces on geometry, landings with spin, hits on a resting ball). Those figures are
averages over bot tapes, not per-regime median and p95 on the human fixtures, and they were not
produced for this purpose. **#211 (PR #2631) reports a four-tick measured floor
and neighbouring-input separability; once that PR is reviewed this section may cite them as
measurements. They are not an acceptance threshold and do not choose a method. Until then every
bound in this note is provisional.**

How the floor is used:

1. For each regime, the separability of two inputs differing by one byte step or by a chosen
   tolerance Δ is `|Δ predicted state over 4 ticks|` against the regime's measured one-step error.
   Steer 0.5 against 0.6 over four ticks is the card's example; #211 shows the calculation. A
   difference above one observed error is not by itself proof that two inputs are identifiable;
   see #211 for how that evidence is labelled.
2. The noise floor weights the score in section 2 step 3 and sets the width of "within the noise
   floor of the best".
3. Where the floor exceeds the separation, the input is `bounded` or `unobservable` in that
   regime and the validation (section 5) must not count it as a miss.

One extra source of floor, specific to replays: the replay stores rotations in a
quantized form (`RB-VERIFY-001` lists quantized rotation decoding among the parser's concerns) and
the 30 Hz grid is a resample, unlike the
BakkesMod captures, which are full floats at 120 Hz. The size of that quantization on the
state, and what it does to the floor, is not measured in this repo (Q4). The validation below
removes it by design (downsampling a capture is lossless in value), so a replay-real error is
an additional, separate measurement.

## 5. Validation

Ground truth is the BakkesMod captures, which hold the real controller input on every 120 Hz
tick (ADR-0005). Procedure for each capture:

1. Take frames at every 4th tick (30 Hz), drop the inputs: this is a replay-shaped trajectory.
2. Run the recovery of sections 2 and 3 on it.
3. Compare recovered against the recorded input, window by window, using the 4-tick mean of
   the recorded input (analog) or "any press in window" (bool). Both are window summaries; they do
   not prove the exact per-tick onset or per-tick value, and an onset tick is reported only as
   "within the window".
4. Report per input, per regime, never pooled across inputs.

The set. The card's "11 captures with real inputs" corresponds to the ten whole clips in
`rb_capture_ingest/fixtures/human/raw/` plus `rusty_bullet/hit_tick_test.jsonl` (the fixtures
README says the session-1 clip was never vendored and that `hit_tick_test` is the one kept
elsewhere). The nine trimmed excerpts in `rb_capture_ingest/fixtures/human/` are cut from these
and are the ones CI reads (`rb_verify_cli/tests/human_captures.rs`); the raw clips are read by
no test. Properties that affect scoring:

- Keyboard and mouse, owner's own sessions, September 2026: analog axes sit mostly at -1, 0
  and 1. This validates a recovery of keyboard-style inputs well and says little about the
  full analog range of a controller (Q5).
- `hittickjump01` and `hittickjump01b` record steer, pitch, yaw and roll as zero throughout (a
  capture defect; throttle is real). They can validate throttle, jump and boost only.
- `walldrive04` has a dodge at 30.175 s with no jump press recorded: score that window as
  excluded, not as a miss.
- The excerpts and the raw clips are `dodge_forward_from_throttle = true` data (ADR-0070): the
  rollouts must use the same flag as `rb-verify --self*`. A controller replay would use it off.
- Known weak sim regimes (wall climb crest, wheels on the ball, ceiling, the hit-tick jump ball)
  are reported as their own rows so a weak floor there does not hide a good result elsewhere.
- Total frames: the ten raw clips sum to 57,062 frames at 120 Hz (3,020 to 10,114 per clip, `wc -l`);
  `hit_tick_test.jsonl` has 5,251 lines.

Metrics, each per input and per regime:

| Metric | Definition |
|---|---|
| Value error | mean and p95 absolute error of the recovered analog value against the window mean, on `identified` windows only |
| Interval cover | share of windows whose `bounded` interval contains the true value (a calibration check; target near the nominal share, not 100 percent), on evidence-separable windows only |
| Coverage | share of windows with status `identified`, `bounded`, `unobservable`, `degraded`, `conflict` |
| Button precision and recall | per window, on any-press-in-window; onset is localised only to the window, not the tick |
| Trajectory replay error | re-simulate the recovered inputs from the first sample with re-anchoring, and score the car and ball position against the capture with the same `DivergenceScore` the fixtures already use; reported next to the same score for the true inputs, which is the best the sim can do on that clip |
| False-identified rate | share of `identified` windows whose value is wrong, measured on evidence-separable windows only (should be low) |
| Ambiguity rate | share of windows marked `unobservable` or `bounded`, reported independently of calibration and false-identified. A truly constant input marked `unobservable` is not counted as a miss |

Proposed shape of pass bars for #214, to be given numbers by the owner after #211 (Q2):
(a) on `identified` windows, p95 value error of each analog input at most a stated multiple of
the byte step; (b) wrong-but-`identified` rate under a stated share; (c) button recall and
precision above stated floors on windows in ground and air regimes, excluding `degraded`;
(d) trajectory replay error within a stated factor of the true-input error on every excerpt in
`human_captures.rs`, using the same bounds table. A bar that depends on a regime the sim does
not model (wall climb, ball contact) is stated as "no worse than the floor", not as accuracy.

Controls belong in the test. Negative control: run recovery on a trajectory with physically
inconsistent state transitions (for example windows shuffled or spliced so that the next sample
cannot follow from the previous one). Every such window must come back
`unsupported_transition` (section 2 step 4); any `identified` or `bounded` status there means the
absolute fit check is missing or too loose, and recovery is broken. Invariance test, not a negative control: replacing a capture's input labels with neutral
values must change nothing, because recovery drops the labels anyway; a result that moves
under label replacement means the labels leaked in.

Replay-real validation (a replay with no truth) is out of scope for pass bars here. The only
check available is consistency: re-simulate the recovered inputs and compare, plus agreement
with the P5 replicated hints. The private replay corpus is not in the repo (`replay-parser-scope.md`).

## 6. Viewer reuse

ADR-0085 already maps `&[PhysicsFrame]` to the existing `Scene`, and slice b6 carries the
`input` timeline strip (throttle, steer, pitch, yaw, roll, jump, boost, handbrake; recorded
beside simulated) from `CarState.input`. Recovered inputs reuse it:

- Write the recovered run as ADR-0005 JSONL (one `PhysicsFrame`-shaped object per tick, car
  `input` filled with the recovered value) and open it as the "sim" file:
  `replay-viewer <capture> --sim <recovered.jsonl>`. In the validation case the truth is the
  capture and the recovered input is the ghost's strip; for a real replay, the replay's own
  trajectory is the main file.
- Four-tick windows expand to four identical ticks in the 120 Hz file.

Gaps the viewer reuse does not close:

- `ControllerInput` has `throttle` and `steer` as plain `f32` and only `pitch`, `yaw`, `roll`
  as `Option` (ADR-0005). "Unobservable" cannot be written for throttle and steer without
  claiming 0.0. And the type has no status or interval at all.
- So either the public type and the capture format grow (a public API and format change that
  CONTRIBUTING asks to discuss first), or the statuses go in a sidecar file beside the JSONL
  that the viewer reads (Q6). This note does not decide.

## 7. Risks

- Hidden drive state (section 2): wrong jump or flip timers make windows after a missed press
  look wrong. The beam and the conflict status are the mitigation; their size is for #214.
- Chaos at contacts: the game itself is not repeatable once two cars touch (scoreboard,
  `spread_report.py`), so any recovery claim in a two-car contact is bounded by the game's own
  spread, not by our floor.
- Sample alignment: the scoreboard shows the scorer's lag selection can hide 1 to 3 tick offsets
  (honest alignment, lag 0). The replay's samples are not exactly on 4-tick boundaries; the
  recovery must take each window's actual elapsed time from the timestamps, as
  `step_recorded` does with `next.timestamp_secs - prev.timestamp_secs`.
- Keyboard-only truth (section 5).

## Open questions for the owner

Each is a design or scope choice, not decided here. Recommendation in brackets.

- **Q1. Method.** Joint coarse-to-fine search per window, or the staged per-axis solve then
  joint refine? [Build the joint search first as the reference, since it has the fewer
  assumptions, and add the staged solve only if #214 measures the joint search too slow.] An ADR
  follows once chosen.
- **Q2. Pass-bar numbers.** The thresholds in section 5. [Set after #211 gives per-regime
  p95 one-step error; express value bars in byte steps.]
- **Q3. Replicated hints.** Does `ReplicatedTorqueInput` carry stick values, and are the
  hints a prior or a constraint? [Treat as a prior; verify in P5 and record the answer as a
  decision.]
- **Q4. Replay state quantization.** Measure it on the committed replays (`419a`, `42f2`, and
  the 868.32.11 sample) before treating replay floors as equal to capture floors. [Yes, as the
  first step of #214.]
- **Q5. More truth.** Is a controller (not keyboard) capture session worth recording, given the
  existing eleven are keyboard? [Not blocking; the validation says so openly.]
- **Q6. Schema.** Extend `ControllerInput` and the capture format, or use a sidecar for status
  and interval? [Sidecar first: no public-API change until the shape has been used.]

## What #214 can build from this

Sections 2 and 3 give the algorithm and the output record; section 4 names the floor and where
it comes from (#211); section 5 gives the data, procedure, metrics and the shape of the pass
bars; section 6 gives the viewer path. What #214 needs from the owner before the final merge:
Q1 and Q2. Everything else has a recommended default.
