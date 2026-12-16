//! The scene: the typed primitives a backend draws. A scene is a flat list in
//! paint order (later items cover earlier ones) and carries no behaviour, so
//! the CPU and GPU backends can be checked against the same one.

use std::sync::Arc;

use crate::paint::Rect;
use crate::text::Weight;

/// `0xRRGGBB`.
pub type Color = u32;

/// One line of interface text, placed on its baseline.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub x: f32,
    pub baseline: f32,
    pub text: String,
    pub weight: Weight,
    pub px: f32,
    pub color: Color,
}

/// A drawable primitive.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A filled box with corners of `radius`.
    Quad {
        rect: Rect,
        radius: f32,
        color: Color,
    },
    /// A `width`-px line just inside a box, with corners of `radius`.
    Border {
        rect: Rect,
        radius: f32,
        width: f32,
        color: Color,
    },
    Text(TextRun),
    /// Opaque `0xRRGGBB` pixels, `width` per row: drawn unscaled at `rect`'s
    /// origin and clipped to `rect`.
    Image {
        rect: Rect,
        width: usize,
        pixels: Arc<[u32]>,
    },
}

/// Items in paint order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub items: Vec<Item>,
}
