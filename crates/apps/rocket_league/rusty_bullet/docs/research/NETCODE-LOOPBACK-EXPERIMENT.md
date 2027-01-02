# Netcode experiment 1: loopback prediction and reconciliation (card #217)

- **What:** two `rb_env::Env` instances in one process, a server and a predicting client, joined by a seeded link with delay and jitter. Harness: `crates/apps/rocket_league/crates/rb_env/examples/netcode_loopback.rs` (an example, not production code). Rerun: `cargo run --release -p rb_env --example netcode_loopback`; checks: `cargo test -p rb_env --example netcode_loopback`.
- **Informs:** card #220 (RB-NET-001 design), ADR-0001.
- **Basis, stated plainly.** Everything below comes from the port alone (no game capture, no real network). The two-`Env` determinism it builds on is card #332's result; GDC-talk claims are treated as hypotheses (card #343) and none is relied on here. Numbers are from one run on one machine of a deterministic harness, so they repeat exactly; they are not samples with a spread.

## Model

Real time runs in 120 Hz ticks. The server steps tick `r`. The client runs `lead` ticks ahead, predicts with its own input at once and sends it stamped with its tick; it reaches the server `latency + jitter` ticks later. The server applies the newest input that has arrived (default input if none). After each tick it sends its `PhysicsFrame`; the client gets it `latency + jitter` ticks later. A snapshot is the **frame only**: no jump timers, suspension state or solver warm-starts. Jitter is `0..=3` ticks (0 to 25 ms), seeded (SplitMix64), applied per message, so messages may arrive out of order.

**The reconciliation is a naive baseline.** It applies every snapshot that arrives, including one older than a snapshot already applied, overwriting and re-simulating the prediction history. With jitter, 153 of the 600 snapshots arrive after a newer one (counted by the harness and checked against a separate computation from the same seeded delays). This is not latest-authoritative or monotonic reconciliation; the jitter rows' jump figures include those stale applications and may be inflated by them. Discarding stale snapshots is a separate experiment, not claimed here.

- **Drive:** 5 s, one car, steering (±0.5 in 0.75 s blocks), boost windows and a jump; the ball is far away and untouched.
- **Hit:** 5 s, one car boosts at a resting ball and hits it (the ball ends over 500 uu from its start; a test checks this).
- **No correction:** the client never reconciles; error = distance between the client's frame for tick `s` and the server's frame `s`, at each snapshot's arrival.
- **Snap + resim / reset + resim:** on each snapshot, `Env::snap` (keeps the client's own hidden state) or `Env::reset` (forgets it) to the server's frame, then re-step the buffered inputs up to the client's current tick. The number is **how far the client's current frame jumps** at that moment: what a player would see as a correction.

Cells are `car mean / car max | ball mean / ball max` in uu over the 600-tick run.

## Results


### Drive, client lead = 0, jitter 0..0 ticks

| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |
|---|---|---|---|
| 0 ms (0 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.00 / 0.00 \| 0.00 / 0.00 | 0.06 / 2.45 \| 0.00 / 0.00 |
| 50 ms (6 ticks) | 85.03 / 112.82 \| 0.00 / 0.00 | 0.38 / 17.04 \| 0.00 / 0.00 | 0.21 / 17.04 \| 0.00 / 0.00 |
| 100 ms (12 ticks) | 171.77 / 229.25 \| 0.00 / 0.00 | 0.54 / 30.03 \| 0.00 / 0.00 | 0.39 / 30.03 \| 0.00 / 0.00 |
| 150 ms (18 ticks) | 257.34 / 345.72 \| 0.00 / 0.00 | 0.73 / 42.43 \| 0.00 / 0.00 | 0.65 / 42.43 \| 0.00 / 0.00 |

### Drive, client lead = one-way latency, jitter 0..0 ticks

| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |
|---|---|---|---|
| 0 ms (0 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.00 / 0.00 \| 0.00 / 0.00 | 0.06 / 2.45 \| 0.00 / 0.00 |
| 50 ms (6 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.41 / 33.95 \| 0.00 / 0.00 | 0.26 / 33.95 \| 0.00 / 0.00 |
| 100 ms (12 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.61 / 65.55 \| 0.00 / 0.00 | 0.49 / 65.55 \| 0.00 / 0.00 |
| 150 ms (18 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.92 / 97.14 \| 0.00 / 0.00 | 0.73 / 97.14 \| 0.00 / 0.00 |

### Drive, client lead = one-way latency, jitter 0..3 ticks

| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |
|---|---|---|---|
| 0 ms (0 ticks) | 36.95 / 68.32 \| 0.00 / 0.00 | 0.11 / 9.73 \| 0.00 / 0.00 | 0.11 / 9.82 \| 0.00 / 0.00 |
| 50 ms (6 ticks) | 36.95 / 68.32 \| 0.00 / 0.00 | 0.53 / 39.61 \| 0.00 / 0.00 | 0.44 / 39.61 \| 0.00 / 0.00 |
| 100 ms (12 ticks) | 36.95 / 68.32 \| 0.00 / 0.00 | 0.96 / 69.43 \| 0.00 / 0.00 | 0.80 / 69.43 \| 0.00 / 0.00 |
| 150 ms (18 ticks) | 36.95 / 68.32 \| 0.00 / 0.00 | 1.47 / 100.45 \| 0.00 / 0.00 | 1.17 / 100.45 \| 0.00 / 0.00 |

### Hit, client lead = 0, jitter 0..0 ticks

| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |
|---|---|---|---|
| 0 ms (0 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.00 / 0.00 \| 0.00 / 0.00 | 0.03 / 0.07 \| 0.00 / 0.01 |
| 50 ms (6 ticks) | 93.70 / 132.67 \| 63.91 / 124.21 | 0.03 / 1.48 \| 0.10 / 33.13 | 0.02 / 0.76 \| 0.10 / 33.07 |
| 100 ms (12 ticks) | 182.05 / 234.24 \| 124.79 / 247.77 | 0.12 / 7.24 \| 0.21 / 66.18 | 0.06 / 1.39 \| 0.21 / 66.07 |
| 150 ms (18 ticks) | 272.16 / 352.58 \| 184.68 / 370.70 | 0.14 / 7.42 \| 0.32 / 99.15 | 0.11 / 1.98 \| 0.32 / 98.99 |

### Hit, client lead = one-way latency, jitter 0..0 ticks

| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |
|---|---|---|---|
| 0 ms (0 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.00 / 0.00 \| 0.00 / 0.00 | 0.03 / 0.07 \| 0.00 / 0.01 |
| 50 ms (6 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.08 / 5.85 \| 0.21 / 66.13 | 0.01 / 0.61 \| 0.21 / 66.02 |
| 100 ms (12 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.06 / 10.39 \| 0.43 / 132.06 | 0.01 / 1.65 \| 0.43 / 131.84 |
| 150 ms (18 ticks) | 0.00 / 0.00 \| 0.00 / 0.00 | 0.03 / 3.73 \| 0.65 / 197.78 | 0.02 / 3.21 \| 0.65 / 197.46 |

### Hit, client lead = one-way latency, jitter 0..3 ticks

| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |
|---|---|---|---|
| 0 ms (0 ticks) | 10.89 / 24.27 \| 30.59 / 68.90 | 0.00 / 0.33 \| 0.00 / 0.00 | 0.03 / 0.33 \| 0.00 / 0.02 |
| 50 ms (6 ticks) | 10.89 / 24.27 \| 30.59 / 68.90 | 0.06 / 6.52 \| 0.22 / 66.41 | 0.02 / 1.57 \| 0.22 / 66.30 |
| 100 ms (12 ticks) | 10.89 / 24.27 \| 30.59 / 68.90 | 0.05 / 6.14 \| 0.44 / 132.61 | 0.02 / 2.69 \| 0.44 / 132.39 |
| 150 ms (18 ticks) | 10.89 / 24.27 \| 30.59 / 68.90 | 0.05 / 3.70 \| 0.66 / 198.62 | 0.03 / 3.70 \| 0.66 / 198.29 |

## What the numbers show

1. **Open-loop determinism holds where it should (tests).** These checks use no reconciliation (`Reconcile::None`) and compare the client's frame with the server's at aligned ticks over exactly 600 snapshots: with zero latency the error is exactly 0.0 for car and ball in all three scenarios; with a fixed 100 ms latency, the client leading by the latency, and constant input, it is exactly 0.0 too. They say nothing about snap or reset. A separate closed-loop control at zero latency, where nothing is re-simulated, shows `snap` jumps exactly 0.0 in Drive and Hit and `reset` does not (car max 2.45 uu in Drive): `reset` forgets hidden state even with nothing to replay.
2. **Without a lead, error grows about linearly with latency.** Drive car error is 85 / 172 / 257 uu mean at 50 / 100 / 150 ms one-way (about 1.7 uu per ms), because the server applies inputs that many ticks late. Hit: 94 / 182 / 272 uu car, with the ball 64 / 125 / 185 uu after the hit.
3. **A client that leads by the one-way latency removes that error exactly when jitter is 0, and jitter brings part of it back.** With 0 to 3 ticks of jitter the open-loop error is 37 uu mean (68 max) in Drive and 11 / 24 (car), 31 / 69 (ball) in Hit, independent of the base latency (the base cancels against the lead).
4. **Reconciling from a frame-only snapshot is not free, even with perfect input knowledge.** Where the open-loop error is 0 (lead = latency, no jitter), a snap or reset and re-simulation still makes the client jump: car max 34 / 66 / 97 uu (50 / 100 / 150 ms) in Drive, about 2.7 to 2.8 uu per re-simulated tick, mean under 1 uu. In Hit the ball jumps up to 66 / 132 / 198 uu (about 5.5 uu per tick) and the car up to 10 uu (snap) or 3 uu (reset). In Drive and for the Hit ball, snap and reset give nearly the same maxima, so forgetting versus keeping the client's hidden state is not what sets them.
5. **Hypotheses, not shown here:** the Drive maxima are largest around the scripted jump and the Hit ball jump is the car-ball contact, so a frame alone seems not to pin down the jump or contact outcome when it is re-simulated from an earlier tick. That matches the knife-edge already recorded as RB-RESEARCH-O020 and cards #1905 and #1982. A test that snapshots on a tick with no jump and no contact, or that adds the hidden state to the snapshot, would separate these.
6. **Mean jump stays small (0.03 to 1.5 uu); the maxima are what a player would see.** Whether that is acceptable is a design choice for #220.

## Limits

- One car, one ball, one scripted input sequence per scenario; a real client has human input with a distribution the scripts do not have.
- Latency and jitter are symmetric and independent per message; no loss, no bursts, no clock drift, no bandwidth limit.
- The lead is set equal to the latency by hand; no clock-sync or adaptive-lead logic is modelled.
- Snapshots arrive every tick; a real server would send fewer, which lengthens every re-simulation window.
- The tests were written with the harness, not before it; they passed on the first run, so none was seen to fail first.
- Reconciliation is the naive baseline described above: stale snapshots are applied, and no latest-snapshot policy is tested.

## Feeds into #220

Measured: latency sets the error without a lead (table rows above); jitter of 0 to 25 ms leaves 11 to 37 uu of mean error even with a lead; frame-only snapshots cost up to about 2.7 uu (car, Drive) or 5.5 uu (ball, Hit) of jump per re-simulated tick. Not measured: what to send beyond the frame, and how far an adaptive lead or input buffering removes the jitter error. Those are the next experiments, not carded here.
