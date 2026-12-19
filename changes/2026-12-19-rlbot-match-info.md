---
category: Changed
changelog: RLBot packets now carry the world gravity and game speed, and a desired state asking to change them is refused with a logged reason instead of ignored (card #1358).
---
## 2026-12-19 - RLBOT-PORT step 5: match info in packets

- **Changed:** `MatchInfo` gains `world_gravity_z` and `game_speed` (wire slots 5 and 6). `Simulation::apply_desired` refuses a message that asks for different values (`Unsupported`, atomic), and the server logs it as `Event::Ignored`. Restating the actual values is accepted.
- **Known limitations:** Chose reporting fixed values over making `rb_env` configurable, as no bot needs it. The live-game bridge reports the stock constants rather than reading the game. Not run against the game.
