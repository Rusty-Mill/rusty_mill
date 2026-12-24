---
category: Fixed
changelog: rusty_bullet no longer adds a dodge on top of a roof auto-flip press.
---
## 2026-12-24 - rusty_bullet: an auto-flip press is the whole press

- **Fixed:** a car on its roof, touching the floor, that pressed jump while holding yaw or pitch got the auto-flip's 200 uu/s pop and a 540 uu/s dodge. The game gives the auto-flip alone (`probe_cornerin_bounce_*` captures, cards #1906 and #208). The port's error on those probes falls from about 315 uu to about 30 uu mean. The recorded `onewheellanding06` press at 5.925 s is not changed by this (its jump is already spent, so the port never dodged there); its 6.4 rad/s spin error stays open (card #1906).
- **Known limitations:** the game's floor-contact flag for that press is a knife edge near the 2.1 uu breaking threshold: `probe_cornerin_bounce_jump2` has the game dodging where the port auto-flips (273 uu mean). A held pitch and roll on a corner (`probe_cornerin_rest_*`) still kicks 3 to 4 ticks later and weaker than the game; that part is not fixed.
