//! Core terminal logic for rusty_term.
//!
//! This module is the platform-independent heart of the emulator, split by
//! standards layer into focused submodules:
//!
//! - [`cell`] — the [`Cell`] atom and Unicode width classification (L05)
//! - [`grid`] — the [`Grid`] screen buffer: scrollback, alt screen, scrolling
//!   region, cursor (L06 state)
//! - [`parser`] — the [`AnsiParser`], a VT100/ECMA-48 escape-sequence state
//!   machine driving the grid (L06)
//! - [`color`] — the ANSI palette and SGR color resolution (L06)
//! - [`osc`] — OSC dispatch: window title, cwd, hyperlinks, clipboard (L08)
//!
//! The parser drives the grid through its semantic API; the grid hands the
//! renderer a [`DirtyFrame`] snapshot. The parser intentionally implements a
//! pragmatic subset of the VT100/ECMA-48 escape repertoire.

#[cfg(any(test, feature = "gui"))]
mod arabic;
#[cfg(any(test, feature = "gui"))]
mod arabic_tables;
mod base64;
#[cfg(any(test, feature = "gui"))]
mod bidi;
#[cfg(any(test, feature = "gui"))]
mod bidi_tables;
#[cfg(any(test, feature = "gui"))]
mod canon_tables;
mod cell;
mod charset;
mod color;
mod gif;
mod grid;
mod inflate;
mod iterm;
mod jpeg;
mod kitty;
#[cfg(any(test, feature = "gui"))]
mod kitty_diacritics;
pub mod kitty_lazy;
mod osc;
mod parser;
mod png;
mod sixel;
mod style;
pub mod time;
mod webp;

#[cfg(feature = "gui")]
pub use bidi::mirrored as bidi_mirrored;
pub use cell::char_width;
pub use cell::{
    ATTR_BG_DEFAULT, ATTR_BLINK, ATTR_BOLD, ATTR_DEFAULT_COLORS, ATTR_DIM, ATTR_FG_DEFAULT,
    ATTR_HIDDEN, ATTR_ITALIC, ATTR_MASK, ATTR_OVERLINE, ATTR_REVERSE, ATTR_STRIKE, ATTR_UNDERLINE,
    ATTR_UNDERLINE_COLOR, Cell, CellColors, ColorRef, UnderlineStyle, WIDE_TRAILER,
};
pub use color::Theme;
#[cfg(feature = "gui")]
pub use color::{contrast_ratio, ensure_contrast};
#[cfg(any(test, feature = "gui"))]
pub use grid::BidiRow;
#[cfg(any(test, feature = "gui"))]
pub use grid::BlockMark;
#[doc(hidden)]
pub use grid::StyleStats;
pub use grid::TextHit;
#[cfg(any(test, feature = "gui"))]
pub use grid::View;
pub use grid::{
    CursorShape, DirtyFrame, Grid, ImageStub, LineAttr, MAX_PLACEMENTS, PROGRAM_STATUS_MAX,
    Placement, SCROLLBACK_MAX, ShellPhase, SnapshotError, StatusSignal,
};
#[cfg(any(test, feature = "gui"))]
pub use grid::{FrameImage, FrameView, RowKey};
#[cfg(feature = "gui")]
pub use grid::{MouseModes, Selection};
pub use parser::AnsiParser;
#[cfg(feature = "gui")]
pub use png::decode as png_decode;
#[cfg(any(feature = "gui", feature = "web-bridge"))]
pub use rusty_base64::encode_standard as base64_encode;

#[cfg(test)]
mod tests;

pub mod checkpoint;
