# BakkesMod audit: what truly needs injection

Status: report only, 2026-12-20, card #166. No code built. Evidence is the repo at the commit this
file landed on; nothing was run on a game machine for this report (parity runs are proposed in
section 5). Rule kept: no reverse engineering of the game client (RB-RESEARCH-O002 stays blocked).

## Answer

**Nothing the project does today needs BakkesMod injection.** Every BakkesMod use is the capture
plugin, and every field it records is also on the `-rlbot` game socket that `rb_rl_game_bridge`
already decodes. Two gaps stop us retiring the plugin today, and both are checks, not blockers:
the socket's input echo (`PlayerInputChange`) is not decoded or verified, and no side-by-side
parity run exists. What only injection can reach (internal wheel, flip and jump state, anything
online) is not used by any spec.

One premise on the card needs correcting: **external methods are not an online route for live
state.** The game socket exists only when the game is launched with `-rlbot`, and the project runs
that offline only (ADR-0059, "Terms: offline only"). Online, the only external sources are
`Launch.log` and replay files (inference from the repo: no document shows a live-state source in
an online match).

## 1. What the project uses BakkesMod for

All of it is `bakkesmod-plugin/rusty_bullet_capture` (plugin 1.5; README there). Nothing else in
the repo calls BakkesMod; `rb_tape_bot` only writes the plugin's job file.

| # | Capability | Mechanism (evidence) |
|---|---|---|
| 1 | Ball and car physics each tick: location, quaternion, linear and angular velocity | `GetRBState()` on ball and `GetCars()` (`RustyBulletCapturePlugin.cpp` `rbActorJson`, `writeFrame`) |
| 2 | Car input as the game applied it | hook of `Function TAGame.Car_TA.SetVehicleInput`, cached per car; `GetInput()` fallback (`inputJson`, plugin 1.3, RB-RESEARCH-O008) |
| 3 | Boost amount | `BoostWrapper::GetCurrentBoostAmount()` x100 (`carJson`) |
| 4 | Tick clock and dedupe | `ball.GetPhysicsFrame()`, `GetPhysicsTime()` (`writeFrame`, line 324) |
| 5 | Remote start and stop of a capture | job file polled each second via `gameWrapper->SetTimeout` (README "Job-file trigger") |
| 6 | Console commands `rb_capture_start`, `rb_capture_stop`; `plugin load` | `cvarManager->registerNotifier` |
| 7 | Manual cross-check of one value against BakkesMod's own overlay | README "Still open"; never done |

Not used, so not audited as needs: BakkesMod training control, state setting (RLBot does it),
overlays, AutoReplayUploader (card says replay-watcher reproduces it externally; its code is not in
this repo, so that claim is the card's, not verified here).

## 2. Classification

| Capability | Class | External route and evidence |
|---|---|---|
| 1 Ball and car physics | **External** | `PlayerPhysicsChange`, `BallPhysicsChange` carry location, rotation, velocity, angular velocity (`RL-GAME-SOCKET-FORMAT.md`, "Game to RLBot messages"). Differences: rotation is a pitch/yaw/roll `Rotator`, the plugin writes a quaternion; the game sends up to 240 messages/s for 120 Hz physics, about half repeat game time (same note, "Behaviour that is not in the bytes") |
| 2 Applied input, bot-driven car | **External** | We send it: `PlayerInput`/`VehicleInput`, and the tape is the input ground truth (O008). `rb_probe` saw 120 packets and frames per second |
| 2 Applied input, human-driven car | **Unproven** | `PlayerInputChange` exists in the schema but `rb_rl_game_bridge` does not decode it (same note, "Not decoded"). Until it is decoded and compared with plugin captures, this is the one place BakkesMod is still the only checked source |
| 3 Boost | **External** | `PlayerBoostChange` (`boost_amount` u8, 0 to 100, same unit as the capture format) |
| 4 Tick clock | **External** | `delta_physics_frames` in `GamePacket`, summed per tick; `rb_rl_game_bridge::tick` already handles repeats |
| 5 Remote start/stop | **Not needed** | An external recorder owns its own file; the job file only exists because the plugin lives inside the game |
| 6 Console commands, `plugin load` | **Not needed** | Same reason. Game commands go through the socket `Exec` command |
| 7 Overlay cross-check | **Drop** | Replace with the socket-vs-plugin parity run (section 5) |

What only injection reaches, none of it used by a spec today: internal car state beyond the socket's
coarse `PlayerPhysicsState` (OnGround, Jumped, DoubleJumped, Dodged, InAir, Demolished), such as
wheel contact flags, flip clock, supersonic, and the plugin's per-tick `SetVehicleInput` timing.
If a future physics question needs those, that is the point to reopen this audit.

State setting, training control and overlays, the three things the card lists as likely injection,
are all RLBot features on the socket: `SetPhysics`, `SetBoost`, `Exec`, `SetPaused`, and the render
commands (same note, "RLBot to game commands"). `BOT-CAPTURE-PLAN.md` already runs state setting
through RLBot and found it exact to the decimal on the first frame.

## 3. EAC and online

- BakkesMod is blocked online by Easy Anti-Cheat (RB-RESEARCH-S005, plugin README). The plugin is
  offline-only by construction.
- The socket route is offline too: it needs the `-rlbot` launch, and ADR-0059 records offline only
  as the working terms. So for live online state **neither route works**; this audit found no
  external source for it.
- Online, external means files: `Launch.log` (match and launch events, as replay-watcher uses it)
  and replay files (`rb_replay_ingest`). Replays lack analog input (ADR-0005), which is why the
  offline capture exists at all.
- Legal line unchanged: the socket format came from `Bridge.dll` under ADR-0083 (wire format only,
  owner-approved, PR #623). A decoder for more messages must stay inside that ADR; anything
  needing the game client itself is RB-RESEARCH-O002 and stays blocked.

## 4. Risks of leaving BakkesMod

- **Patch fragility moves, it does not vanish.** The plugin needs a rebuild after every game or
  BakkesMod patch (plugin README, `preflight.ps1`); the coordinator reports BakkesMod 231 needed
  safe mode off after the Dec 17 patch (not checked here). The socket format is Psyonix's and a
  patch could change it; our decoder is pinned to Bridge v0.9.2 (ADR-0083).
- The plugin has two known capture holes (O009, a 5-tick hole per capture; 2 to 7 ticks missing at
  the state-set frame). A socket recorder is a separate path and might not share them. Unmeasured.
- The socket decoder has only an author-reported live run (2026-10-11) behind it (`RL-GAME-SOCKET-FORMAT.md`
  "Verification"); no run compares it with the plugin.

## 5. Proposed follow-up cards (not created; wait for Nano's review)

1. **Socket recorder to capture JSONL.** Adapter from `rb_rl_game_bridge` ticks to the ADR-0005
   format: rotator to quaternion, drop repeated messages, boost 0 to 100. Done when `rb-verify`
   ingests its output.
2. **Parity run on the game machine.** One tape (for example `prompt_dodge`) recorded by plugin
   and socket recorder at once; diff per tick. Answers hole behaviour, rotation convention, tick
   alignment. Needs the game machine; run there, not in a cloud session.
3. **Decode and verify `PlayerInputChange`.** Compare with plugin inputs for a human-driven and a
   bot-driven car. Closes the one "unproven" row.
4. **Document replay-watcher in the repo** (or point to where it lives) so the online route is
   reviewable; today only the card describes it.
5. **Retire the plugin** after 1 to 3 pass and Nano agrees; keep the source until then. Drop the
   overlay cross-check and the `rb_tape_bot` job-file path with it.
