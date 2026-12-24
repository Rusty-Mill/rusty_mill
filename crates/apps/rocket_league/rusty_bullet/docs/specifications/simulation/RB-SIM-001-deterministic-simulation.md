# RB-SIM-001 — Deterministic Simulation

- Version: 0.4.0
- Status: Draft (card #1345 implements FR-001 to FR-007, FR-009 (inputs 1 to 4), FR-010 to FR-012 and FR-015; card #1913 builds FR-008; input 5 is open)
- Owners: baileyrd
- Depends on: RB-PHYSICS-001
- Supersedes: none

## Purpose and scope

The port steps identically given identical initial state and inputs. Phase 3's rollback netcode
(ADR-0001, `RB-NET-001`) re-simulates ticks on the client and must land exactly where the server
did; a tick that differs in one bit makes every later tick differ. This spec says what
"identical" means, over which axes it must hold now and which later, which inputs prove it, and
what CI runs. `PHASE-2-DETERMINISM` exits when every FR marked **now** below passes in CI.

## Non-goals

- Physics behaviour (RB-PHYSICS-001's concern); only the property layered on top of it.
- Matching the real game's determinism. The game is not a reference here.
- Bit-exactness across operating systems, CPU architectures or compiler versions. That is
  specified (FR-013, FR-014) but marked **later**; ADR-0086 records how it would be reached.
- Golden hash files committed to the repo. Physics changes on purpose all the time
  (RB-PHYSICS-001 is at 0.163); a committed hash would fail on every fidelity PR. Determinism is
  checked by comparing runs against each other, never against a stored answer.

## Context and terminology

- **Tick**: one `Env::step` (1/120 s). **Run**: `Env::reset` followed by N steps of one input
  tape.
- **Tape**: the per-tick `ControllerInput` list for every car, plus the start `PhysicsFrame`
  and the `Env` settings (teams, boost pads, match flow, kickoff slots, match length).
- **State hash**: the 64-bit value defined in FR-001/FR-002. A **hash stream** is the list of
  state hashes after `reset` and after each tick.
- **Divergence**: two hash streams differ at some tick. The first such tick is *the*
  divergence tick.
- **Same target**: the same compiled artifact, or the same toolchain, target triple, libc and
  CPU feature set. Everything under "now" below is same target.

## Definition of "identical"

Two runs are identical when their hash streams are equal at every tick. The stream is
bitwise: floats compare by `f32::to_bits`, so `0.0` and `-0.0` differ and a NaN equals only the
same NaN payload. This is stricter than `rb_domain::divergence::score` being zero (a tolerance-based score over observed frames); a run that scores zero but whose hashes differ is a failure, because the difference is state the score cannot see yet.

## Requirements

Each FR names the test that proves it. **now** FRs gate `PHASE-2-DETERMINISM`; **later** FRs
gate Phase 3 netcode against a heterogeneous fleet and are tracked, not enforced.

### State and hashing

- `RB-SIM-001-FR-001` (open, **now**): `rb_domain` exposes `fn frame_hash(&PhysicsFrame) -> u64`,
  pure and total. It is FNV-1a 64-bit (offset `0xcbf29ce484222325`, prime `0x100000001b3`) over
  this byte sequence, all integers and floats little-endian: `timestamp_secs` bits; the ball's
  position, rotation (x, y, z, w), velocity, angular velocity; then the car count as `u32`, and
  per car in `Vec` order `player_id`, position, rotation, velocity, angular velocity,
  `boost_amount` bits, and the input as in `rb_env/tests/determinism.rs::bits` (a presence byte,
  then the fields; an absent axis is `0u8`, a present one `1u8` plus its bits). FNV-1a is
  specified rather than `DefaultHasher` because `DefaultHasher` is not stable across Rust
  releases or processes. No dependency is added.
  Proof: `rb_domain` unit tests: a hand-computed vector for one fixed frame (the algorithm is
  frozen by it); changing any single field by one ulp changes the hash (one case per field);
  the same frame gives the same hash; car order matters.
- `RB-SIM-001-FR-002` (open, **now**): `Env::state_hash(&self) -> u64` covers the *whole*
  simulation state, not just the frame: the frame hash of the current observation, then every
  hidden field that influences a later tick, in a fixed order. The hidden set is: each car's
  `DriveState` (jump, double-jump and flip timers and flags, wall-contact flags, handbrake
  state), each body's sleep timers and sleeping flag, `elapsed_secs`, the dynamic manifold
  `ContactCache`s (ordered by key, never by `HashMap` iteration order), the net meshes' point
  positions and velocities, boost pad timers and pickup flags, the match `Flow` phase and tick
  counters, `kickoffs`, and the respawn picks. A frame hash alone is insufficient: a flip timer
  that differs by one tick leaves the frame equal until the flip fires.
  Confirmed against the structs by card #1345: the list is complete but for fields it left
  unnamed, now covered: each car's input as the world holds it (`car_inputs`), `tick_count` and
  the ball-hit and bump cooldown ticks, the car team, demolished, respawn timer and settling
  flags, kickoff spots, supersonic flags, `car_static_manifolds` and `ball_mesh_manifolds` (the
  persistent contact manifolds), each body's accumulated force and torque, and the gravity, boost
  rate and car-ball tuning (constant, hashed anyway). `Env::hash_sections` and
  `PhysicsWorld::hidden_sections` destructure `Env` and `PhysicsWorld` without `..`, so a new field
  fails to compile until it is hashed or listed as constant. The hidden groups are hashed as FNV-1a
  over the types' `Debug` text, which prints every field, private ones included, and an `f32` in
  its shortest exact form; it is exact for every float but a NaN payload (FR-012 rules NaN out).
  Only `frame_hash` has the frozen byte layout.
  Proof: a unit test per hidden field group: perturb it on a cloned `Env`, `state_hash` changes
  while `frame_hash` of the observation is unchanged. A review-time checklist item: adding a
  field to `PhysicsWorld`, `Env` or `Flow` must add it to `state_hash`; the test
  `state_hash_covers_every_field` destructures each struct exhaustively (no `..`) so a new
  field fails to compile until it is hashed or marked as constant configuration.
- `RB-SIM-001-FR-003` (open, **now**): a hash stream is `[state_hash after reset, state_hash
  after tick 1, ..., after tick N]`. The harness API is
  `fn hash_stream(tape: &Tape) -> Vec<u64>`, with `Tape` a serialisable value (start frame,
  settings, inputs) so a child process can be handed one by file. The in-process half exists:
  `rb_env/tests/determinism.rs` already proves two `Env`s agree on frame bits, an `Env` reused
  after `reset` matches a fresh one, and a match-flow run stays equal; they move onto
  `state_hash`.

### Axes

| Axis | Required | FR |
|---|---|---|
| Same process, twice, fresh `Env` | now | FR-004 |
| Same process, `Env` reused after `reset` | now | FR-004 |
| Separate processes, same binary | now | FR-005 |
| Different thread: main, a spawned thread, N concurrent threads | now | FR-006 |
| Debug vs release, same target | now | FR-007 |
| x86_64 Linux vs x86_64 Windows | later | FR-013 |
| Compiler version bump | later | FR-014 |
| Other CPU architectures (aarch64, wasm32) | later, not scheduled | FR-013 |

- `RB-SIM-001-FR-004` (open, **now**): two fresh `Env`s, and one fresh and one that already ran
  a different tape then `reset`, produce equal hash streams for every tape in FR-009.
  Proof: `rb_env/tests/determinism.rs`.
- `RB-SIM-001-FR-005` (open, **now**): the same tapes run in two separate child processes of
  the same binary produce equal hash streams. This catches state that survives only inside a
  process (address-dependent ordering, `RandomState` seeds, uninitialised memory, statics).
  Proof: test `separate_processes_agree` spawns `std::env::current_exe()` twice with
  `--exact hash_child` (or the dedicated binary of card #1345), each printing one
  `tape_id tick hash` line per tick; the parent compares byte for byte. Negative control:
  FR-010.
- `RB-SIM-001-FR-006` (open, **now**): the stream does not depend on which thread runs the
  sim or how many run at once. The sim itself is single-threaded and must stay so (FR-008).
  Proof: test runs each tape on the main thread, on one spawned thread, and on 4 spawned
  threads at once (each with its own `Env`); all streams equal.
- `RB-SIM-001-FR-007` (open, **now**): a `debug` build and a `release` build of the same
  commit on the same target give equal hash streams. Rust does not contract `a*b+c` into an
  FMA and does not reassociate floats, so optimisation level cannot change results unless a
  `target-cpu`/`target-feature` flag or `-ffast-math`-like option sneaks in; this FR guards
  that. Proof: CI job builds both profiles, each run prints its streams, a script compares
  them. The workspace sets no `target-cpu`; a `RUSTFLAGS` containing `target-cpu` or
  `target-feature=+fma` in any workflow touching `rb_env` fails the job (grep step).
- `RB-SIM-001-FR-008` (built, card #1913, **now**): the sim crates (`rb_domain`, `rb_physics_bullet`,
  `rb_env`) contain none of these, enforced by a test or lint, not by review: wall clock
  (`Instant`, `SystemTime`), `thread::spawn`/rayon, unseeded randomness, `HashMap`/`HashSet`
  *iteration* (`iter`, `keys`, `values`, `drain`, `into_iter`, `for` over one) whose order can
  reach state, `f32::mul_add`, `static mut`, environment variables. Lookups (`get`, `entry`,
  `insert`) on a `HashMap` are fine; `mesh.rs` and `solver.rs` use them that way today.
  Proof: one std-only test, `rb_env/tests/banned_nondeterminism.rs`, scans their `src/` and fails
  with file and line (clippy `disallowed-*` cannot express hash-map iteration, so one scanner
  covers the whole list). A line whose order is erased carries `// fr008-allow: <reason>`
  (`PhysicsWorld::hash_sections` sorts the warm-start cache before hashing). Fixtures prove each
  banned token and each iteration form fails.
  The scan is a line heuristic, not a parser: it covers qualified paths (`std::env::vars_os`,
  `std::collections::HashMap::new()`), but a hash container is tracked by the name it is
  declared with, so one returned from a call, held in a tuple or aliased under a new name is not
  seen, and tokens in string literals or block comments are not told apart. Review still owns
  those.
- `RB-SIM-001-FR-009` (open, **now**): the inputs below all run in every **now** FR.
- `RB-SIM-001-FR-010` (open, **now**): the checks can fail. A perturbed run (one car's `steer`
  changed by one input quantisation step, 1/127, at one tick; one ulp is erased by
  `drive::quantize_input`, which turns every analog axis into a byte, found by card #1345) must produce a different state hash at that tick and every
  tick after the effect reaches the state; a perturbed start frame (one ulp on the ball's `z`)
  must differ from tick 0. The separate-process test also runs once with the parent flipping
  one input bit in the child's argument and asserts the child's stream differs.
  Proof: tests `perturbed_input_changes_hash`, `perturbed_start_changes_hash`.
- `RB-SIM-001-FR-011` (open, **now**): a failure names the divergence: the harness reports
  tape id, first divergent tick, and, when both streams carry per-section hashes (frame, ball,
  each car, hidden groups), which section differs first. The hash stream line format is
  `tape_id tick state frame ball car0 car1 ... hidden` with 16-digit lowercase hex, so a
  mismatch points at a field group without a debugger.
- `RB-SIM-001-FR-012` (open, **now**): non-finite state is a failure. After every tick of
  every tape no position, rotation, velocity, angular velocity or boost value is NaN or
  infinite, and every rotation quaternion has length within `1e-3` of 1. A NaN hashes
  deterministically and would hide a bug behind "identical".
  Proof: assertion in the stream generator.
- `RB-SIM-001-FR-013` (open, **later**): x86_64 Linux and x86_64 Windows give equal hash
  streams. Blocked on libm: `f32::sin`, `cos`, `tan`, `acos`, `atan2`, `hypot`, `powf`, `powi`
  and `sqrt` in the sim crates lower to the platform math library (glibc, musl, UCRT), which
  may round differently. `sqrt` is correctly rounded by IEEE 754 and is not the risk; the
  transcendentals are. ADR-0086 proposes the route (one math seam over the pure-Rust `libm`
  crate). Not scheduled until the netcode needs it. When it is, the CI proof is the FR-005
  stream from the Linux job compared with the Windows job's, uploaded as artifacts.
- `RB-SIM-001-FR-014` (open, **later**): a Rust toolchain bump (the pin in `rust-toolchain.toml`)
  does not change any hash stream. The toolchain bump PR runs the FR-005 streams on the old and
  new toolchain and attaches both; a difference is reported on the PR, and either the code is
  fixed or the bump records that the stream changed and why. Because the transcendentals are
  platform libm calls, not compiler code, an unchanged stream is likely but not promised.

### Inputs (FR-009)

1. **Scripted tape.** `scripted(car, tick)` from `rb_env/tests/determinism.rs`: four cars, 2400
   ticks (20 s), driving, steering, boost, handbrake, jump, dodge, air control. Moves to a
   shared test-support module so the process test reuses it.
2. **Committed capture tapes.** Every `*.capture.jsonl` under
   `crates/rb_capture_ingest/fixtures/human/` and the scenario fixtures the golden gate uses
   (`tools/rb_tape_bot/fixtures/`, `rb_verify_cli/tests/golden_captures.rs`), fed their recorded
   input (`compare_scenario_recorded` path). They contain no personal data (ADR-0066). The
   harness reads the files; it adds none.
3. **Seeded fuzz.** Random drives on fixed seeds 501 to 524 (the seeds of the scoreboard in
   `CHANGELOG.md`) plus ball-fuzz seeds with random start state, from an in-repo generator:
   SplitMix64 (the 64-bit mixer with constants `0x9e3779b97f4a7c15`, `0xbf58476d1ce4e5b9`,
   `0x94d049bb133111eb`) seeded by the integer, so the generator is itself frozen and no `rand`
   dependency is needed. Each seed makes one start frame and one input per car per tick.
   Ticks per fuzz tape: 1200 (10 s).
4. **Match flow.** The chaser match of `rb_env/tests/determinism.rs` (60 s match, kickoffs,
   goal replays, the match end), because match flow adds hidden state.
5. **RLBot lockstep.** `rb_rlbot_core::Simulation` with two `CustomBot` players, a fixed
   `ControllerState` per frame number, and `step` called at fixed frame counts, no wall clock.
   The compared value is the hash of the `GamePacket` for every frame (every field the wire
   type carries, hashed in declaration order by the same FNV-1a), plus `Env::state_hash` of
   the inner `Env`. Includes one `DesiredGameState` injection mid-run (the one input a client
   can change besides controls) at a fixed frame. Proof: `rb_rlbot_core/tests/determinism.rs`
   (two `Simulation`s in process, negative controls) and `rb_verify_cli/tests/determinism_processes.rs`
   (the `rlbot-lockstep` stream of `rb-hash-streams` in two child processes). The packet is hashed
   through its `Debug` text, which names every field and prints floats exactly. Built by card #1914:
   1500 frames on the PR profile, 3000 nightly, the injection at frame 1000 (after the 850-tick
   first countdown).

Coverage rule: a tape is added to the list by adding it to the harness's table; a new capture
fixture or fuzz seed range is not included automatically, so CI time stays bounded and known.

### CI

- `RB-SIM-001-FR-015` (open, **now**): CI runs FR-004, FR-005, FR-006, FR-010, FR-012 on every
  PR touching `crates/apps/rocket_league/crates/{rb_domain,rb_physics_bullet,rb_env,
  rb_rlbot_core}` or the harness, in the existing rocket_league nextest scope, Linux only, in
  under 60 seconds total on the runner (the scripted tape is the long one; budget is spent by
  trimming fuzz tapes, not by dropping a FR). FR-007 runs in the same job as an extra step
  (release build then run, compare with the debug stream). FR-008 runs with the workspace
  lints. The nightly workflow runs the full seed range (501 to 524 and 24 ball-fuzz seeds at
  full length) and fails on any divergence. FR-013/014 have no CI job until scheduled.
  The job and the harness binary are card #1345.

## Architecture and interfaces

- `rb_domain::frame_hash` (FR-001): pure, no I/O.
- `Env::state_hash`, `Env::hash_sections` (FR-002, FR-011): in `rb_env`; hidden state is read
  through accessor methods on `PhysicsWorld`, which stay `pub(crate)`-narrow.
- `rb_env::determinism` module (or a dev-only crate if it must not ship): `Tape`, tape table,
  SplitMix64, `hash_stream`. Test-only code stays out of the production path.
- One harness binary, `rb-hash-streams`, prints streams and is what the process tests and the
  CI compare step run.

## Data/state and invariants

- A tick is a pure function of (full sim state, inputs). No tick reads the clock, the
  environment, memory addresses or a thread id.
- All time is the tick count; `elapsed_secs` is advanced by adding the constant `dt`, never
  read from outside.
- `state_hash` after `snap(frame)` or `reset(frame)` depends on the frame and settings alone,
  not on what the `Env` ran before (FR-004).
- `peek` does not change `state_hash`.

## Errors, failure, recovery, and observability

A divergence is reported as in FR-011 and fails the test. Local debugging: re-run with
`HASH_SECTIONS=1` to print the section hashes; compare with `diff` of two stream files. There
is no recovery path in the simulator: if a divergence is found, it is a bug in the sim, not
something to tolerate (the relaxation to "close enough per the divergence metric" in the 0.1.0
placeholder is withdrawn).

## Security, privacy, and compatibility

Tapes contain no personal data (ADR-0066). The hash is not a security primitive.
`frame_hash` is frozen by FR-001's test vector; changing it is a spec change, because stored
hash streams (nightly artifacts, future netcode checksums) depend on it.

## Acceptance criteria

`PHASE-2-DETERMINISM` is met when all **now** FRs (FR-001 to FR-012, FR-015) are implemented and
their tests pass in CI on `main`, and the nightly full-seed run has been green for 7 days. The
roadmap's "repeated-run divergence score is zero" is satisfied by FR-004 and FR-005 (hash
equality implies a zero score).

## Verification plan

| FR | Test | Where it runs |
|---|---|---|
| 001 | `rb_domain` hash vector and per-field tests | PR, nextest |
| 002 | `state_hash` hidden-field tests, exhaustive destructure test | PR, nextest |
| 003, 004 | `rb_env/tests/determinism.rs` on `state_hash` | PR |
| 005 | `separate_processes_agree` | PR |
| 006 | `thread_independent` | PR |
| 007 | release-vs-debug step | PR, extra step |
| 008 | clippy config plus source-grep test | PR |
| 009 | harness table covers the five input kinds | PR |
| 010 | perturbation tests | PR |
| 011 | format test on a forced mismatch | PR |
| 012 | finite and unit-quaternion assertion | PR |
| 013, 014 | none yet | later |
| 015 | the job itself; nightly full seeds | PR and nightly |

Card #1345 builds FR-001, FR-002, FR-003, FR-005, FR-009 (inputs 1 to 4), FR-010, FR-011, FR-012
and FR-015. FR-004 and FR-006 are small and ride with it; FR-007 and FR-008 and input 5 (RLBot
lockstep) may land as follow-up cards if #1345 runs long; each stays unmet until built.

## Traceability

See [docs/traceability/TRACEABILITY.md](../../traceability/TRACEABILITY.md).

## Open questions

- Hidden-state completeness (FR-002): the list above was written from reading
  `PhysicsWorld`, `Env` and `Flow`; #1345 must confirm it against the structs and add any
  field it finds. The exhaustive-destructure test is the safeguard.
- Whether `ContactCache` impulses (warm-start) belong in `state_hash` as raw bits (chosen) or
  are rebuilt each tick and need not be. `resolve_dynamic_manifolds` reads the cache from the
  previous tick, so they carry state; if #1345 shows a cache is cleared before use, it drops
  out.
- Whether the nightly job should also hash the full-length 24 ball-fuzz seeds on Windows once
  FR-013 is scheduled (needs a Windows runner minute budget decision).

## Change history

- 0.4.0 (2026-12-22): card #1913: FR-008 built as a source scan test run in the determinism CI job.
- 0.3.0 (2026-12-21): card #1345: harness and CI built. FR-010 perturbs by one quantisation
  step (an ulp does not survive input quantisation). FR-002's hidden set confirmed and extended.
  Release and debug streams equal on the PR profile. Open: FR-008, input 5 (RLBot lockstep).

- 0.3.1 (2026-12-22): card #1914: input 5 (RLBot lockstep) built into `rb-hash-streams`.
  Open: FR-008.

- 0.2.0 (2026-12-20): full spec: bitwise definition, the hash, axes with now/later, inputs,
  FR-001 to FR-015, CI. Withdraws the "close enough per the divergence metric" fallback.
  ADR-0086 proposed. Card #1343.
- 0.1.0 (2026-08-28): Placeholder created at bootstrap; full spec deferred to Phase 2 start.
