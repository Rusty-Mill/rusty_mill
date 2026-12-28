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

/// How a glass surface looks. The CPU backend draws only `tint`, `opacity`
/// and `rim`: a translucent fill with a rim line and no blur (D1132). A GPU
/// backend with a backdrop pass also reads `blur` and `refraction`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Colour laid over what is behind.
    pub tint: Color,
    /// How much of the tint covers the backdrop, `0.0..=1.0`.
    pub opacity: f32,
    /// Colour of the 1-px edge line.
    pub rim: Color,
    /// Backdrop blur radius in px (GPU backends only).
    pub blur: f32,
    /// How far the backdrop bends at the edge, in px (GPU backends only).
    pub refraction: f32,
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
    /// A glass surface: a rounded box that shows what is behind it, tinted.
    Glass {
        rect: Rect,
        radius: f32,
        material: Material,
    },
    Text(TextRun),
    /// Everything after this item draws only inside the box (`None`: anywhere).
    /// It sets the clip rather than nesting it: the tree emits the enclosing
    /// clip again when a scroll box ends.
    Clip(Option<Rect>),
    /// A `width`-px stroke along polylines (a line, polyline or flattened
    /// path, already transformed), with round caps and joins. Coverage is
    /// [`crate::vector::coverage`] on every backend.
    Stroke {
        lines: Arc<Vec<Vec<(f32, f32)>>>,
        width: f32,
        color: Color,
    },
    /// The closed polylines `lines` filled with `color` (non-zero winding,
    /// each subpath closed implicitly; already transformed), antialiased at
    /// the edge. Coverage is [`crate::vector::fill_coverage`] on every
    /// backend.
    Fill {
        lines: Arc<Vec<Vec<(f32, f32)>>>,
        color: Color,
    },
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
