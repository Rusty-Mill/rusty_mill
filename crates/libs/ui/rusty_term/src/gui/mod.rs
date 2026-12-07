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
//! - [`input`] — native key encoding (winit key → terminal bytes).
//! - [`window`] — the `winit` event loop + window tying it together.

mod access;
mod banner;
#[doc(hidden)]
pub mod bench;
mod blocks;
mod boxdraw;
mod chrome;
mod confirm;
mod cpu;
mod damage;
pub mod explorer;
mod explorer_view;
mod floats;
mod font;
#[cfg(feature = "gui-gpu")]
mod gpu;
pub(crate) mod input;
pub mod keymap;
mod layout;
#[expect(dead_code)] // wired by the tab in a later slice (#1416)
mod lel;
#[expect(dead_code)] // wired by the tab in a later slice (#1416)
mod lel_act;
mod lel_feed;
#[cfg_attr(not(test), expect(dead_code))] // wired by the tab in a later slice (#1416)
mod lel_inbox;
#[cfg_attr(not(test), expect(dead_code))] // wired by the tab in a later slice (#1416)
mod lel_map;
#[cfg_attr(not(test), expect(dead_code))] // wired by the tab in a later slice (#1416)
mod lel_spend;
#[cfg_attr(not(test), expect(dead_code))] // wired by the tab shell in a later slice (#1416)
mod lel_tab;
mod lel_ui;
#[cfg_attr(not(test), expect(dead_code))] // wired by the tab shell in a later slice (#1416)
mod lel_view;
mod link_policy;
mod link_trust;
mod motion;
mod mouse;
mod overview;
mod overview_view;
mod pace;
mod paint;
mod palette;
mod palette_view;
mod popover;
mod prefix;
mod render;
mod ribbon;
mod settings;
mod shape;
pub mod source;
mod strip;
mod tab;
mod taskbar;
mod text;
mod window;

pub use window::run_attached;
