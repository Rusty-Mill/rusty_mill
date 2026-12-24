//! Native window backend — the `tcore-font` / `tcore-app` fork.
//!
//! Renders the terminal into a standalone OS window instead of into a host
//! terminal, encoding real key events natively rather than relaying them. Built
//! behind the `gui` feature so the default terminal stays library-light.
//!
//! Layers:
//! - [`access`] — AccessKit accessibility-tree integration (C20): exposes the
//!   visible screen text and cursor position to assistive technology.
//! - [`font`] — monospace glyph rasterization (`rusty_font`), shared by renderers.
//! - [`cpu`] — software compositor: a [`crate::core::Grid`] into a pixel buffer
//!   (presented via `softbuffer`); pure and headless-testable.
//! - [`render`] — the `Renderer` trait + CPU (`softbuffer`) presenter.
//! - [`pace`] — paces output-driven repaints to the display refresh.
//! - [`settings`] — the in-app settings page model (values + persistence).
//! - [`source`] — the session-source port: where a pane's terminal comes
//!   from (a local shell, or a mux block from `wheelhouse`).
//! - [`gpu`] — wgpu glyph-atlas renderer (behind `gui-gpu`).
//! - `postfx` — the user WGSL post-process pass over the GPU frame (C61 T7).
//! - [`input`] — native key encoding (winit key → terminal bytes).
//! - [`window`] — the `winit` event loop + window tying it together.

// The pixel layer lives in `rusty_render`; these keep the old module paths.
use rusty_render::{chrome, paint, text, widgets};

mod access;
mod banner;
#[doc(hidden)]
pub mod bench;
mod blocks;
mod boxdraw;
#[cfg(test)]
mod chrome_presets;
mod confirm;
mod cpu;
mod damage;
pub mod explorer;
mod explorer_view;
mod floats;
mod font;
pub mod glass_flags;
#[cfg(feature = "gui-gpu")]
mod gpu;
pub(crate) mod input;
pub mod keymap;
mod layout;
mod link_policy;
mod link_trust;
mod motion;
mod mouse;
mod overview;
mod overview_view;
mod pace;
mod palette;
mod palette_view;
mod popover;
#[cfg(feature = "gui-gpu")]
mod postfx;
mod prefix;
mod render;
mod ribbon;
mod settings;
mod settings_view;
mod shape;
pub mod source;
mod strip;
mod tab;
mod taskbar;
mod window;

pub use rusty_render::{
    Chrome, Frame, Id, Item, Material, Node, Pixmap, Rect, Scene, UiText, Weight, compose, icons,
};
pub use rusty_ui::{Act, Focus, Input, Route, Skin};
pub use tab::{Badge, ExternalTab, Poster, TabConfirm, TabKey, TabPointer};
pub use window::{run_attached, run_attached_tabs};
