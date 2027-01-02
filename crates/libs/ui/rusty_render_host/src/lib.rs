//! The pure core of a native UI host (UI SDK slice H, card #1863; D1174).
//!
//! A window shell (winit and a wgpu surface, a later slice behind a feature)
//! owns the OS and calls [`Host::handle`] with [`HostEvent`]s and asks
//! [`Frames::next`] when to draw. Everything here is deterministic and
//! testable without a window or a GPU: the shell injects events and a clock.
//!
//! With the `winit` feature, [`shell`] is that window shell: it turns winit
//! events into [`HostEvent`]s, drives [`Frames`] with the event loop's control
//! flow, and hands each frame to the app to present. With `softbuffer`,
//! [`cpu::CpuPresenter`] is the CPU presenter an app calls from `present`; with
//! `gpu`, [`gpu::GpuPresenter`] draws it with wgpu instead. [`clipboard`] is
//! the text clipboard the app reaches through `Cx`; the `clipboard` feature
//! backs it with the OS. [`dialogs`] is the same for file and message
//! dialogs, behind the `dialogs` feature.

pub mod clipboard;
pub mod commands;
#[cfg(feature = "softbuffer")]
pub mod cpu;
pub mod dialogs;
pub mod edges;
mod event;
mod frames;
#[cfg(feature = "gpu")]
pub mod gpu;
mod host;
#[cfg(feature = "winit")]
pub mod shell;
mod typed;
pub mod window;

pub use event::{HostEvent, HostKey};
pub use frames::{Frames, Next};
pub use host::Host;
pub use typed::{EditKey, Mods, Typed};
pub use window::{Config, WindowKey};
