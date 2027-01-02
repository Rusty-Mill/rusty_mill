//! What names a window and describes how to open one. Pure data: the winit
//! shell acts on it, and an app reaches it through [`Commands`](crate::commands::Commands).

use rusty_render::Flags;

/// Names one of the app's windows for the run; never reused once closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowKey(pub(crate) u32);

impl WindowKey {
    /// The window `run` opens first.
    pub const MAIN: Self = Self(0);
}

/// How to open a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub title: String,
    /// Initial inner size in logical px.
    pub size: (f64, f64),
    /// Accessibility flags winit cannot read from the OS.
    pub flags: Flags,
    /// Whether the OS draws the title bar and frame. Off: the app draws its
    /// own bar and drives the window with `Cx::window`.
    pub decorations: bool,
}
