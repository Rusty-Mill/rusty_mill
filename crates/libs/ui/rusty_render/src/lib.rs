//! Rendering primitives shared by the terminal GUI and the Wheelhouse board
//! UI: a CPU [`Pixmap`], proportional interface text, widgets and the chrome
//! colour tokens. Pure computation: no I/O, no windowing, and it builds for
//! `wasm32-unknown-unknown`.

pub mod chrome;
pub mod glyph;
pub mod paint;
pub mod text;
pub mod widgets;

pub use chrome::Chrome;
pub use paint::{Pixmap, Rect, icons};
pub use text::{UiText, Weight};
