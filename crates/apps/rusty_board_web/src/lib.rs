//! The Mill Board columns in a browser (card #1834, slice G5 of the Rust UI pilot).
//!
//! [`Host`] is the browser's counterpart of Wheelhouse's `BoardHost`: it owns
//! a [`rusty_board_ui`] tab and paints it with the CPU backend into an RGBA
//! buffer the page puts on a canvas. It does no I/O and holds no token: it
//! hands the page the read it wants as an [`Ask`] (operation and arguments,
//! for `POST /api/<op>`), and the page, which owns `fetch` and the token,
//! hands the answer back to [`Host::reply`].
//!
//! Read-only: only navigation keys are taken, and a card's comment, move and
//! approval paths are never reached, so the host cannot ask for a write.
//!
//! The [`ffi`] module is the module's plain C ABI (no `wasm-bindgen`, D23).
//! It is the only code here that needs `unsafe`.
#![deny(unsafe_code)]

pub mod ffi;
mod host;
pub mod mirror;

pub use host::{Ask, Frame, Host, Key};
