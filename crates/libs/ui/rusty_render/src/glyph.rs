//! A rasterized glyph bitmap and the `rusty_font` outline-to-coverage step
//! that makes one, shared by the terminal grid and the interface text.

use rusty_font::{Font, GlyphOutline as SovereignOutline, Point as SovereignPoint, Rasterizer};

/// A rasterized glyph: a `width × height` 8-bit coverage (alpha) bitmap plus its
/// placement relative to the cell pen origin (left edge, text baseline).
pub struct Glyph {
    pub width: usize,
    pub height: usize,
    /// X offset from the cell's left edge to the bitmap's left column.
    pub left: i32,
    /// Y offset from the text baseline to the bitmap's top row (negative = up).
    pub top: i32,
    /// Row-major coverage, `len() == width * height`.
    pub coverage: Vec<u8>,
    /// Row-major straight-alpha color pixels (`0xAARRGGBB`), for color-emoji
    /// bitmap strikes (CBDT/sbix). `None` for ordinary fg-tinted glyphs.
    /// `coverage` still carries the alpha channel, so a renderer without a
    /// color path (the GPU atlas) degrades to a monochrome silhouette.
    pub color: Option<Vec<u32>>,
}

impl Glyph {
    /// An empty (whitespace / unoutlined) glyph.
    pub fn blank() -> Glyph {
        Glyph {
            width: 0,
            height: 0,
            left: 0,
            top: 0,
            coverage: Vec::new(),
            color: None,
        }
    }
}

/// Rasterize a glyph id to a coverage bitmap.
///
/// `rusty_font`'s outline is in raw font-space (origin at the baseline, y
/// increasing *upward*), and its `Rasterizer` scans a target buffer's row
/// `y` against that same literal (scaled) coordinate — row 0 sits near the
/// baseline, not the glyph's top. This shifts and flips the outline into
/// the tight, top-down pixel-space box this module's callers expect
/// (matching the previous `ab_glyph` backend's convention): pixel row 0 is
/// the glyph's topmost row, column 0 its leftmost column.
pub fn rasterize_id(font: &Font, ratio: f32, id: u16) -> Glyph {
    let Some(outline) = font.glyph_outline(id) else {
        return Glyph::blank();
    };
    // Truly empty glyphs (space, and any glyph with no outline) come back
    // with no points; nothing to draw. Composite glyphs are decomposed by
    // rusty_font itself (real component outlines, not a bounding box) as
    // of the pin in Cargo.toml, so this is no longer a composite-glyph gap.
    if outline.points.is_empty() {
        return Glyph::blank();
    }
    let (min_x, min_y, max_x, max_y) = (outline.min_x, outline.min_y, outline.max_x, outline.max_y);
    if max_x <= min_x || max_y <= min_y {
        return Glyph::blank();
    }

    // Outward-rounded pixel-space bounding box, so no edge coverage is
    // clipped by an inward rounding error.
    let left_px = (min_x as f32 * ratio).floor();
    let bottom_px = (min_y as f32 * ratio).floor();
    let right_px = (max_x as f32 * ratio).ceil();
    let top_px = (max_y as f32 * ratio).ceil();
    let width = (right_px - left_px) as usize;
    let height = (top_px - bottom_px) as usize;
    if width == 0 || height == 0 {
        return Glyph::blank();
    }

    // Shift into the box's own coordinate space (in font units, so the
    // Rasterizer's internal `* ratio` still applies) and flip Y so an
    // increasing pixel row moves *down* the glyph, not up.
    let shift_x = left_px / ratio;
    let flip_y = top_px / ratio;
    let points: Vec<SovereignPoint> = outline
        .points
        .iter()
        .map(|p| SovereignPoint::new(p.x - shift_x, flip_y - p.y, p.on_curve))
        .collect();
    let shifted = SovereignOutline {
        points,
        contour_ends: outline.contour_ends,
        ..SovereignOutline::default()
    };

    let coverage = Rasterizer::new(width, height).rasterize(&shifted, ratio);
    Glyph {
        width,
        height,
        left: left_px as i32,
        top: -top_px as i32,
        coverage,
        color: None,
    }
}
