//! The pure core of a native UI host (UI SDK slice H, card #1863; D1174).
//!
//! A window shell (winit and a wgpu surface, a later slice behind a feature)
//! owns the OS and calls [`Host::handle`] with [`HostEvent`]s and asks
//! [`Frames::next`] when to draw. Everything here is deterministic and
//! testable without a window or a GPU: the shell injects events and a clock.

mod event;
mod frames;
mod host;

pub use event::{HostEvent, HostKey};
pub use frames::{Frames, Next};
pub use host::Host;
