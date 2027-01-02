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
mod form;
mod icons;
mod kit;
mod layer;
mod overlay;
mod popover;
mod rich;
mod route;
mod select;
mod skin;
mod splitter;
mod text_area;
mod text_buffer;
mod text_layout;
mod tree;
mod windowed;

pub use blocks::{Block, BlockLayout, blocks};
pub use focus::Focus;
pub use form::{FormItem, form_row, form_section};
pub use icons::Icon;
pub use kit::{checkbox, tabs};
pub use layer::{layer, layer_scroll, reachable, settle};
pub use overlay::{Entry, button, dialog, menu};
pub use popover::{MAX_COORD, Side, place, tooltip, tooltip_size};
pub use rich::{Span, Style, wrap, wrap_additive};
pub use route::{Act, Input, Key, Msg, Route};
pub use select::{select, select_menu};
pub use skin::Skin;
pub use splitter::{Axis, Split, handle_px, split, split_pos};
pub use text_area::{Motion, TextArea};
pub use text_buffer::TextBuffer;
pub use text_layout::TextLayout;
pub use tree::{Row, tree};
pub use windowed::{max_offset, visible, windowed};
