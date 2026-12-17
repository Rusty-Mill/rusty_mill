---
category: Added
changelog: Glass chrome follows reduced transparency and increased contrast from config and, on macOS and Linux, the OS (card #1843).
---
## 2026-12-17 - Reduced transparency and increased contrast for glass chrome

- **Added:** `[window] reduce_transparency` and `[window] high_contrast` in the terminal config, each `"system"` (default), `"on"` or `"off"`, like `reduce_motion`. On: glass chrome draws opaque. `rusty_term::gui::glass_flags::flags(&config)` resolves them, with `reduce_motion`, into `rusty_render::Flags`: an override wins, otherwise the OS is asked once per process. macOS reads `com.apple.universalaccess` `reduceTransparency` and `increaseContrast`; Linux reads GNOME's `high-contrast`. No signal means off. The tools run through the same bounded reader as the reduce-motion probe.
- **Changed:** Wheelhouse passes those flags to the Mill Board tab (`BoardHost::new(board, flags)`); `WHEELHOUSE_GLASS=0` still turns glass off and `WHEELHOUSE_REDUCE_TRANSPARENCY=1` still forces opaque, on top of the config and the OS.
- **Windows:** no probe yet, by Nano's choice (D1164): reading `EnableTransparency` or the high-contrast setting needs a `windows-sys` feature or a new dependency. Set the two keys by hand there.
- **Not here:** the Accessibility settings page does not exist in code yet, so there is no row for these keys; they are config-file keys for now.
- **Tests:** the keys parse system/on/off and warn on a bad value; an override never probes the OS; forced settings give opaque flags; the gsettings reader accepts only true and false; the board host keeps the base flags and adds the environment's.
