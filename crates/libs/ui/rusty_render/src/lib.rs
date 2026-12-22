//! Rendering primitives shared by the terminal GUI and the Wheelhouse board
//! UI: a CPU [`Pixmap`], proportional interface text, widgets and the chrome
//! colour tokens. Pure computation: no I/O, no windowing, and it builds for
//! `wasm32-unknown-unknown`.

pub mod chrome;
mod cpu;
pub mod damage;
pub mod focus;
pub mod glyph;
pub mod motion;
pub mod paint;
pub mod route;
pub mod scene;
pub mod text;
pub mod tree;
pub mod vector;
pub mod widgets;

pub use chrome::{Chrome, Skin};
pub use damage::{GLASS_REACH, MAX_REFRACTION, damage};
pub use focus::Focus;
pub use motion::{Flags, Spring};
pub use paint::{Pixmap, Rect, icons};
pub use route::{Act, Input, Key, Msg};
pub use rusty_term_core::Theme;
pub use scene::{Item, Material, Scene, TextRun};
pub use text::{UiText, Weight};
pub use vector::Transform;
pub use tree::{Dir, Frame, Hit, Id, Node, Region, compose};
