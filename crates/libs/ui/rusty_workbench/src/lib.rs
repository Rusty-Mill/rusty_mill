//! The workbench above `rusty_ui` (card #1868, Nano's go D1249): the parts
//! every screen shares and none should rebuild: what can be done (commands),
//! which keys do it (keybindings with user overrides) and the tab
//! strip's state. Layout and settings arrive in later slices, drawn from
//! Wheelhouse's tab seam.
//!
//! Pure computation with no dependencies: a host turns its own key events into
//! a [`Chord`], asks the [`Keymap`] for the command, and runs it.

mod chord;
mod command;
mod keymap;
mod tabs;

pub use chord::{Chord, Key, Mods, ParseError};
pub use command::{Command, Registry, RegistryError};
pub use keymap::{Keymap, Problem};
pub use tabs::{Badge, Change, Tab, TabError, TabId, Tabs};
