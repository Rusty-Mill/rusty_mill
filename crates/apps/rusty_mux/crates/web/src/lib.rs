//! Web client core for rusty_mux (C15 W1, card #284; handoff D440, D441).
//!
//! [`View`] takes the bytes of one block's connection, as the server sends
//! them after the handshake (length-prefixed frames), and keeps the block's
//! screen: a `Checkpoint` transfer ends at `Ready`, then `Output` runs through
//! the same parser the TUI and GUI use. It exposes the grid as a flat cell
//! buffer for a canvas to paint. No I/O, no clock; the page owns the socket.
//!
//! The [`ffi`] module is the module's plain C ABI (no `wasm-bindgen`, D23).
//! It is the only code here that needs `unsafe`.
#![deny(unsafe_code)]

pub mod ffi;
mod modes;
mod view;

pub use modes::{Action, Button, Modes, Mods, Tracking, mouse_report};
pub use view::{CELL_WORDS, Cursor, Lease, View};
