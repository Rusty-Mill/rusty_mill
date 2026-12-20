# RLBot v5 wire spec (`rb_rlbot_wire`)

Status: **repo-internal.** The schema repository shows no licence file, so this spec is written from protocol behaviour and
our own vectors. **Do not publish it outside this repository** until the licence question
(`RLBOT-PORT.md` section 8, question 4) is answered.

Schema revision described: `c38374e` (`rb_rlbot_wire::SCHEMA_REV`). Golden vectors are made by `rlbot_flat` 0.6.0
(planus) at that revision, `crates/apps/rocket_league/crates/rb_rlbot_wire/tests/fixtures/mod.rs`. Core's own submodule
revision was **not** read, so drift against a running core is a known gap (see "Not verified").

## Framing

A `u16` big-endian length, then one FlatBuffers payload. Client to core: `InterfacePacket`. Core to client: `CorePacket`.
Each is a table with one required union field `message` (slot 0 the tag, slot 1 the table; tag 0 is none, members count from 1).
A payload over 65,535 bytes cannot be framed (`frame::frame` returns `FrameTooLarge`). The largest message, a full
`BallPrediction` (720 slices of 52 bytes), is about 37.5 KB and fits (tested).

## Session order

1. Client sends `ConnectionSettings` (agent id, wants ball predictions, wants comms, close between matches).
2. Core answers a valid one with `ControllableTeamInfo`, `MatchConfiguration` and `FieldInfo`, in any order. An anonymous
   client (empty agent id) gets the last two only.
3. Client finishes its own start-up and sends `InitComplete`; the match does not start until every session has.
4. Per tick core sends `BallPrediction` (if asked for) before `GamePacket`; the client answers with one `PlayerInput`
   per controllable car. A missed tick reuses the previous input.
5. Either side may ping: `PingRequest` is answered by `PingResponse` with the same `cookie`.
6. `RenderingStatus` is pushed by core when an agent's permission changes; a client may ask for a change.
7. `DisconnectSignal` ends the session in either direction.

Steps 1 to 6 follow the RLBot wiki (`rusty_bullet/docs/research/RLBOT-V5-WIKI-ANALYSIS.md` section 2) and our live-core
runs (`rb_rl_game_bridge/tests/real_core.rs`); `rb_rlbot_core` implements the server side of 1 to 4 and 7.

## Client to core: `InterfaceMessage` (17 members)

| Tag | Member | Coverage | Notes |
|---|---|---|---|
| 1 | `DisconnectSignal` | modelled | empty table |
| 2 | `StartCommand` | modelled | `config_path`; our core ignores it |
| 3 | `MatchConfiguration` | modelled | field by field, see `types.rs` |
| 4 | `PlayerInput` | modelled | `player_index` and `ControllerState` |
| 5 | `DesiredGameState` | modelled | partial vectors; match info refused unless equal to the real values |
| 6 | `RenderGroup` | `Other(6)` | |
| 7 | `RemoveRenderGroup` | `Other(7)` | |
| 8 | `MatchComm` | `Other(8)` | |
| 9 | `ConnectionSettings` | modelled | |
| 10 | `StopCommand` | modelled | `shutdown_server` |
| 11 | `SetLoadout` | `Other(11)` | |
| 12 | `InitComplete` | modelled | empty table |
| 13 | `RenderingStatus` | **modelled** | `index`, `is_bot`, `status`; core here ignores it (logged) |
| 14 | `PingRequest` | modelled | `cookie` |
| 15 | `PingResponse` | modelled | same table as 14 |
| 16 | `UpdatePerformanceMonitor` | `Other(16)` | |
| 17 | `ConsoleCommand` | `Other(17)` | |

## Core to client: `CoreMessage` (10 members)

| Tag | Member | Coverage | Notes |
|---|---|---|---|
| 1 | `DisconnectSignal` | modelled | the client should exit |
| 2 | `GamePacket` | modelled | 120 Hz in our core |
| 3 | `FieldInfo` | modelled | boost pads and goals; tiles not modelled |
| 4 | `MatchConfiguration` | modelled | |
| 5 | `MatchComm` | `Other(5)` | |
| 6 | `BallPrediction` | **modelled** | required vector of `PredictionSlice` (`game_seconds` + 48-byte `Physics`), 720 at 120 Hz |
| 7 | `ControllableTeamInfo` | modelled | `team` and `{index, identifier}` per car |
| 8 | `RenderingStatus` | **modelled** | same table as 13 |
| 9 | `PingRequest` | modelled | |
| 10 | `PingResponse` | `Other(10)` | core's reply to a client ping; our core does not answer client pings |

An unmodelled member decodes to `Other(tag)` and cannot be encoded; a tag outside the union is `UnknownUnion`.

## Coverage for M7 (native RLBot server, card #1259)

Every message the server reads or writes in the session order above is modelled and round-trips in
`tests/golden.rs`: `ConnectionSettings`, `InitComplete`, `PlayerInput`, `MatchConfiguration`, `FieldInfo`,
`ControllableTeamInfo`, `GamePacket`, ping both ways, `RenderingStatus` both ways, `BallPrediction`. 16 of 27 union
members are modelled; the 11 left as `Other(tag)` are listed in the tables. A generator is not worth building yet
(far below ~60 types); revisit when render groups or comms are added.

## Not verified

- Behaviour beyond the wiki: what core does on bad ordering, a second `ConnectionSettings`, `close_between_matches`,
  rendering when `DebugRendering.AlwaysOff` (`RLBOT-PORT.md` question 6).
- Real-core captures of `RenderingStatus` and `BallPrediction`: none exist; the vectors are `rlbot_flat` output. A run
  sheet for capturing them is on card #164 (needs the game, so it is Nano's to run).
- Our core sends no `BallPrediction` or `RenderingStatus` yet; wiring them into `rb_rlbot_core` is M7 work.
