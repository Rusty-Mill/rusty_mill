//! The UI SDK above `rusty_render` (card #1889, Nano's 2026-12-18 decision):
//! widgets, scroll behaviour, input routing and theming. `rusty_render` keeps
//! only drawing (pixels, nodes, frames, glass, clip, custom paint, vectors).
//!
//! Pure computation: no I/O, no windowing, and it builds for
//! `wasm32-unknown-unknown`. The native host lives in `rusty_render_host`.
//! Code arrives from `rusty_render` in a separate move (card #1890).

/// The drawing layer this crate builds on, so a UI app needs one dependency.
pub use rusty_render as render;

mod blocks;
mod focus;
mod icons;
mod kit;
mod overlay;
mod rich;
mod route;
mod skin;
mod text_buffer;
mod text_field;
mod text_layout;
mod tree;

pub use blocks::{Block, blocks};
pub use focus::Focus;
pub use icons::Icon;
pub use kit::{checkbox, tabs};
pub use overlay::{Entry, button, dialog, menu};
pub use rich::{Span, Style, wrap};
pub use route::{Act, Input, Key, Msg, Route};
pub use skin::Skin;
pub use text_buffer::TextBuffer;
pub use text_field::{TextField, TextKey};
pub use text_layout::TextLayout;
pub use tree::{Row, tree};
