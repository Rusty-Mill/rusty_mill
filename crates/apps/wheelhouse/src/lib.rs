//! rusty_mux's GUI client: a server window drawn in rusty_term's native
//! window, through its session-source port (`rusty_term::gui::source`,
//! pack D101).
//!
//! [`keys`] names blocks and windows by the window's keys, [`tree`] turns
//! a server layout into the window's, [`floats`] its floating blocks, [`session`] keeps the session the
//! top strip shows, and [`headers`] what each block's header says. [`source`] attaches to a server session and shows its
//! active window: a block connection per shown block, its input lease
//! following the shared focus (pack D102).

// WASI exercises the actual preview without the native GUI and mux.
#[cfg(not(target_arch = "wasm32"))]
pub mod board;
#[cfg(any(target_os = "linux", windows))]
pub mod dialer;
#[cfg(not(target_arch = "wasm32"))]
pub mod floats;
#[cfg(not(target_arch = "wasm32"))]
pub mod glass;
#[cfg(not(target_arch = "wasm32"))]
pub mod headers;
#[cfg(not(target_arch = "wasm32"))]
pub mod hub;
#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod lease;
#[cfg(not(target_arch = "wasm32"))]
pub mod lel;
pub mod markdown;
#[cfg(not(target_arch = "wasm32"))]
mod pipe;
#[cfg(not(target_arch = "wasm32"))]
pub mod portfolio;
#[cfg(not(target_arch = "wasm32"))]
pub mod router;
#[cfg(not(target_arch = "wasm32"))]
pub mod session;
#[cfg(any(target_os = "linux", windows))]
pub mod source;
#[cfg(not(target_arch = "wasm32"))]
pub mod tree;
#[cfg(not(target_arch = "wasm32"))]
pub mod workspace;
