//! Rendering primitives shared by the terminal GUI and the Wheelhouse board
//! UI: a CPU [`Pixmap`], proportional interface text, widgets and the chrome
//! colour tokens. Pure computation: no I/O, no windowing, and it builds for
//! `wasm32-unknown-unknown`.

pub mod chrome;
mod cpu;
pub mod damage;
pub mod glyph;
pub mod motion;
pub mod paint;
pub mod scene;
pub mod text;
pub mod tree;
pub mod vector;
pub mod widgets;

pub use chrome::Chrome;
pub use damage::{GLASS_REACH, MAX_REFRACTION, damage};
pub use motion::{Flags, Spring};
pub use paint::{Pixmap, Rect, icons};
pub use rusty_term_core::Theme;
pub use scene::{Item, Material, Scene, TextRun};
pub use text::{UiText, Weight};
pub use tree::{Access, Dir, Frame, Hit, Id, Node, Region, Role, Semantics, compose};
pub use vector::Transform;
