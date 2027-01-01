---
category: Added
changelog: rusty_ui routes Escape, arrow keys and pointer move, press and release (with coordinates); rusty_render_host maps them from winit.
---
## 2027-01-01 - rusty_ui: Escape, arrows, hover and drag input

- **Added:** `Key::{Escape, Up, Down, Left, Right}`, `Input::{Move, Press, Release}` and `Act::{Key, Hover, Press, Release}` in `rusty_ui`; `HostKey` and `HostEvent` carry them and the winit shell sends them (card #2025).
- **Changed:** public enums `Key`, `Input`, `Act`, `HostKey` and `HostEvent` gain variants; exhaustive matches outside the repo need an arm.
- **Fixed:** `rusty_wiki`'s window and the `board` example act only on `Act::Activate`, so a hover, a press or Escape no longer presses Mount or picks a card.
- **Known limitations:** a pointer message goes to the topmost target under the pointer, so a drag that leaves every target says nothing and the app tracks it from the press. Moves over a target wake the app and redraw.
- **Fixed (rusty_wiki):** the page editor acts only on activations (and wheel turns), so the new pointer and key messages cannot press Save, Reload or Discard.
