//! Glyph rasterization for the window backend.
//!
//! A monospace glyph cache over a TrueType/OpenType font (via `rusty_font`,
//! the in-house sfnt/glyf parser + scanline rasterizer). Renderers consume
//! rasterized coverage bitmaps through the [`GlyphSource`] trait — which a
//! test mock also implements, so the rasterizers can be verified headlessly
//! without a real font file.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use rusty_font::{Font, GlyphOutline as SovereignOutline, Point as SovereignPoint, Rasterizer};

use super::shape::Shaper;

/// A rasterized glyph: a `width × height` 8-bit coverage (alpha) bitmap plus its
/// placement relative to the cell pen origin (left edge, text baseline).
pub(crate) struct Glyph {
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
    fn blank() -> Glyph {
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

/// Bold/italic combination selecting which face renders a cell.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(crate) enum Style {
    #[default]
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl Style {
    /// Map SGR bold/italic flags to a [`Style`].
    pub(crate) fn new(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (false, false) => Style::Regular,
            (true, false) => Style::Bold,
            (false, true) => Style::Italic,
            (true, true) => Style::BoldItalic,
        }
    }
}

/// Font files for a session: the required regular face, optional styled faces,
/// and a fallback chain tried (in order) for glyphs the main font lacks.
#[derive(Clone, Default)]
pub(crate) struct FontSet {
    pub regular: Vec<u8>,
    pub bold: Option<Vec<u8>>,
    pub italic: Option<Vec<u8>>,
    pub bold_italic: Option<Vec<u8>>,
    pub fallback: Vec<Vec<u8>>,
    /// A color-emoji font's raw bytes (CBDT or sbix bitmap strikes), for the
    /// color-glyph path; `None` when no emoji font was found.
    pub emoji: Option<Vec<u8>>,
}

impl FontSet {
    /// Make the bold faces the base: bold becomes regular, bold-italic becomes
    /// italic. A set with no bold face is returned unchanged.
    pub(crate) fn bold_base(mut self) -> Self {
        let Some(bold) = self.bold.clone() else {
            return self;
        };
        self.regular = bold;
        if self.bold_italic.is_some() {
            self.italic = self.bold_italic.clone();
        }
        self
    }
}

/// User cell-metric adjustments: line height as a multiple of the font's
/// natural height, and extra horizontal advance in whole device pixels.
/// One value feeds both renderers and the PTY grid size (via [`GlyphSource`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct FontMetrics {
    pub line_height: f32,
    pub letter_spacing: i32,
}

impl Default for FontMetrics {
    fn default() -> Self {
        FontMetrics {
            line_height: 1.0,
            letter_spacing: 0,
        }
    }
}

impl FontMetrics {
    /// Clamp into the supported ranges; a non-finite line height is 1.0.
    pub(crate) fn new(line_height: f32, letter_spacing: i32) -> Self {
        let (lh_lo, lh_hi) = crate::config::LINE_HEIGHT;
        let (ls_lo, ls_hi) = crate::config::LETTER_SPACING;
        let line_height = if line_height.is_finite() {
            line_height
        } else {
            1.0
        };
        FontMetrics {
            line_height: line_height.clamp(lh_lo, lh_hi),
            letter_spacing: letter_spacing.clamp(ls_lo, ls_hi),
        }
    }

    /// Adjust natural `(cell_w, cell_h, baseline)`. Height scales by
    /// `line_height` (min 1 px) and the baseline moves by half the change, so
    /// text stays vertically centred; width grows by `letter_spacing` (min 1 px).
    pub(crate) fn apply(self, w: usize, h: usize, baseline: i32) -> (usize, usize, i32) {
        let nh = ((h as f32 * self.line_height).round() as usize).max(1);
        let nw = (w as i32 + self.letter_spacing).max(1) as usize;
        let base = baseline + (nh as i32 - h as i32).div_euclid(2);
        (nw, nh, base)
    }

    /// Horizontal glyph shift that keeps a glyph centred in its adjusted cell.
    fn glyph_dx(self) -> i32 {
        self.letter_spacing.div_euclid(2)
    }
}

/// Source of cell metrics and rasterized glyphs. [`FontCache`] is the real
/// implementation; tests provide a deterministic mock.
pub(crate) trait GlyphSource {
    /// Cell size in pixels, `(width, height)`.
    fn cell_size(&self) -> (usize, usize);
    /// Distance from the cell top down to the text baseline, in pixels.
    fn baseline(&self) -> i32;
    /// The (cached) rasterized glyph for `ch` in `style`.
    fn glyph(&mut self, ch: char, style: Style) -> Rc<Glyph>;
    /// Shape a run of cells (same style, single-width, printable) into a sequence
    /// of `(glyph, span)`, where `span` is the number of cells the glyph covers
    /// (>1 for a ligature). The summed spans equal `text.len()`. The default maps
    /// each char to its own glyph — no ligatures; [`FontCache`] overrides it with
    /// GSUB shaping.
    fn shape(&mut self, text: &[char], style: Style) -> Vec<(Rc<Glyph>, usize)> {
        text.iter().map(|&c| (self.glyph(c, style), 1)).collect()
    }
}

/// Source of [`FontCache::id`].
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A glyph cache over `rusty_font` fonts at a fixed pixel size, with
/// bold/italic faces and a fallback chain.
pub(crate) struct FontCache {
    /// `[Regular, Bold, Italic, BoldItalic]`; index 0 is always present, the
    /// others fall back to Regular when a variant font wasn't provided.
    faces: [Option<Font>; 4],
    /// Per-face GSUB ligature shapers (same indexing as `faces`); `None` when the
    /// face has no `liga`/`calt` lookups or ligatures are disabled.
    shapers: [Option<Shaper>; 4],
    /// A color-emoji font's raw bytes, parsed on demand for bitmap strikes
    /// (`rusty-ttf-parser` borrows, so the bytes are kept, not a `Face`).
    emoji: Option<Vec<u8>>,
    /// Fonts tried in order when the chosen face lacks a glyph (CJK, symbols, …).
    fallback: Vec<Font>,
    /// Target pixel em size. Each face can have its own `units_per_em`, so
    /// the pixels-per-font-unit ratio `rusty_font` rasterizes with is
    /// computed per face at each call site, not stored pre-divided here.
    scale: f32,
    cell_w: usize,
    cell_h: usize,
    baseline: i32,
    /// X shift applied to font glyphs so letter spacing keeps them centred.
    dx: i32,
    cache: HashMap<(char, Style), Rc<Glyph>>,
    /// Glyphs rasterized by glyph id (ligatures / contextual substitutions),
    /// which the `(char, Style)` cache can't key.
    gid_cache: HashMap<(u16, Style), Rc<Glyph>>,
    /// Unique per cache built, so a frame drawn with another font (a zoom,
    /// a config reload) never matches one drawn with this.
    id: u64,
}

impl FontCache {
    /// Build a cache from a [`FontSet`] at a `px` pixel size. Cell metrics come
    /// from the regular face. `None` if the regular bytes aren't a usable font.
    pub(crate) fn new(set: FontSet, px: f32, ligatures: bool) -> Option<Self> {
        let mut shapers: [Option<Shaper>; 4] = [None, None, None, None];
        if ligatures {
            shapers[0] = Shaper::new(set.regular.clone());
        }
        let regular = Font::parse(&set.regular).ok()?;
        let ratio = px / regular.units_per_em() as f32;
        let advance = regular.advance_width(regular.glyph_index('M').unwrap_or(0));
        let cell_w = (advance as f32 * ratio).ceil().max(1.0) as usize;
        let cell_h = ((regular.ascender() - regular.descender() + regular.line_gap()) as f32
            * ratio)
            .ceil()
            .max(1.0) as usize;
        let baseline = (regular.ascender() as f32 * ratio).ceil() as i32;
        // Parse a styled variant, building its GSUB shaper from the same bytes.
        let styled = |slot: usize, bytes: Option<Vec<u8>>, sh: &mut [Option<Shaper>; 4]| {
            let bytes = bytes?;
            if ligatures {
                sh[slot] = Shaper::new(bytes.clone());
            }
            Font::parse(&bytes).ok()
        };
        let faces = [
            Some(regular),
            styled(1, set.bold, &mut shapers),
            styled(2, set.italic, &mut shapers),
            styled(3, set.bold_italic, &mut shapers),
        ];
        let fallback = set
            .fallback
            .into_iter()
            .filter_map(|b| Font::parse(&b).ok())
            .collect();
        Some(FontCache {
            faces,
            shapers,
            fallback,
            emoji: set.emoji,
            scale: px,
            cell_w,
            cell_h,
            baseline,
            dx: 0,
            cache: HashMap::new(),
            gid_cache: HashMap::new(),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// Apply user cell metrics. Call right after [`FontCache::new`], before any
    /// glyph is drawn (the caches are cleared).
    pub(crate) fn with_metrics(mut self, m: FontMetrics) -> Self {
        let (w, h, b) = m.apply(self.cell_w, self.cell_h, self.baseline);
        self.cell_w = w;
        self.cell_h = h;
        self.baseline = b;
        self.dx = m.glyph_dx();
        self.cache.clear();
        self.gid_cache.clear();
        self
    }

    /// This cache's identity: equal only for frames drawn with the same
    /// faces, size and shaping.
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Whether any face has an active GSUB shaper — i.e. ligatures are enabled
    /// in config and the font actually carries `liga`/`calt` lookups. Renderers
    /// use this to skip run planning entirely when shaping is a 1:1 no-op.
    /// Only the GPU renderer (`gpu.rs`) calls this today, so a `gui`-without-
    /// `gui-gpu` build (CI's default combo) sees it as unused.
    #[cfg_attr(not(feature = "gui-gpu"), allow(dead_code))]
    pub(crate) fn has_ligatures(&self) -> bool {
        self.shapers.iter().any(|s| s.is_some())
    }

    /// The face that has a glyph for `ch` in `style`: the styled face (or regular
    /// if that variant is absent), else the first fallback font covering `ch`,
    /// else the styled face (renders notdef).
    /// Rasterize `ch` from the color-emoji font's bitmap strikes (CBDT/sbix
    /// PNG), scaled to the cell height, or `None` when no emoji font is
    /// loaded / it lacks the char / the strike isn't PNG. Only consulted for
    /// emoji-block scalars so ordinary text never pays the lookup (G24).
    fn color_emoji(&self, ch: char) -> Option<Glyph> {
        if !matches!(ch as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F | 0x2049 | 0x203C)
        {
            return None;
        }
        let data = self.emoji.as_deref()?;
        let face = rusty_ttf_parser::Face::parse(data, 0).ok()?;
        let gid = face.glyph_index(ch)?;
        let (cw, chh) = self.cell_size();
        let img = face.glyph_raster_image(gid, chh as u16)?;
        if img.format != rusty_ttf_parser::RasterImageFormat::PNG {
            return None;
        }
        let decoded = crate::core::png_decode(img.data)?;
        if decoded.width == 0 || decoded.height == 0 {
            return None;
        }
        // "Contain"-fit into the emoji's two-cell footprint, preserving
        // aspect (bitmap strikes are square in practice).
        let max_w = (cw * 2).max(1);
        let scale = (chh as f32 / decoded.height as f32).min(max_w as f32 / decoded.width as f32);
        let w = ((decoded.width as f32 * scale).round() as usize).max(1);
        let h = ((decoded.height as f32 * scale).round() as usize).max(1);
        let mut color = Vec::with_capacity(w * h);
        let mut coverage = Vec::with_capacity(w * h);
        for y in 0..h {
            let sy = y * decoded.height / h;
            for x in 0..w {
                let sx = x * decoded.width / w;
                let i = (sy * decoded.width + sx) * 4;
                let (r, g, b, a) = (
                    decoded.rgba[i],
                    decoded.rgba[i + 1],
                    decoded.rgba[i + 2],
                    decoded.rgba[i + 3],
                );
                color.push(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32);
                coverage.push(a);
            }
        }
        Some(Glyph {
            width: w,
            height: h,
            left: 0,
            top: -self.baseline() + (chh as i32 - h as i32), // bottom-align in the cell
            coverage,
            color: Some(color),
        })
    }

    fn face_for(&self, ch: char, style: Style) -> &Font {
        let styled = self.faces[style as usize]
            .as_ref()
            .unwrap_or_else(|| self.faces[0].as_ref().unwrap());
        if styled.glyph_index(ch).is_some() {
            return styled;
        }
        self.fallback
            .iter()
            .find(|f| f.glyph_index(ch).is_some())
            .unwrap_or(styled)
    }

    /// The face index used to shape and render `style`: the styled face if
    /// present, else regular (index 0). Shaping (cmap + GSUB) and outlining must
    /// use the same face so glyph ids line up.
    fn eff_face(&self, style: Style) -> usize {
        if self.faces[style as usize].is_some() {
            style as usize
        } else {
            0
        }
    }

    /// Rasterize and cache a glyph by glyph id (ligatures / contextual
    /// substitutions, which the `(char, Style)` cache can't key), outlined from
    /// face `eff`.
    fn glyph_by_gid(&mut self, gid: u16, eff: usize, style: Style) -> Rc<Glyph> {
        if let Some(g) = self.gid_cache.get(&(gid, style)) {
            return Rc::clone(g);
        }
        let face = self.faces[eff]
            .as_ref()
            .unwrap_or_else(|| self.faces[0].as_ref().unwrap());
        let ratio = self.scale / face.units_per_em() as f32;
        let mut g = rasterize_id(face, ratio, gid);
        g.left += self.dx;
        let g = Rc::new(g);
        self.gid_cache.insert((gid, style), Rc::clone(&g));
        g
    }
}

impl GlyphSource for FontCache {
    fn cell_size(&self) -> (usize, usize) {
        (self.cell_w, self.cell_h)
    }

    fn baseline(&self) -> i32 {
        self.baseline
    }

    fn glyph(&mut self, ch: char, style: Style) -> Rc<Glyph> {
        if let Some(g) = self.cache.get(&(ch, style)) {
            return Rc::clone(g);
        }
        // Box-drawing / blocks / braille / Powerline are synthesized at exact
        // cell geometry instead of asking the font — seamless joins beat any
        // font's own metrics-mismatched glyphs (G25).
        let (cw, chh) = self.cell_size();
        let g = Rc::new(
            super::boxdraw::synthesize(ch, cw, chh, self.baseline())
                .or_else(|| self.color_emoji(ch))
                .unwrap_or_else(|| {
                    let face = self.face_for(ch, style);
                    let ratio = self.scale / face.units_per_em() as f32;
                    let g = rasterize(face, ratio, ch);
                    // Nerd Font icons and other Private Use Area glyphs are
                    // frequently drawn larger than the cell their width-1
                    // classification allots; contain-fit them so icons never
                    // clip or bleed into the neighbor cell (Ghostty-style
                    // glyph constraining).
                    // Shift first, so a PUA glyph is fitted to the cell it is
                    // finally drawn in and never leaves it.
                    let mut g = g;
                    g.left += self.dx;
                    if is_private_use(ch) {
                        constrain_to_cell(
                            g,
                            crate::core::char_width(ch).max(1) * cw,
                            chh,
                            self.baseline(),
                        )
                    } else {
                        g
                    }
                }),
        );
        self.cache.insert((ch, style), Rc::clone(&g));
        g
    }

    fn shape(&mut self, text: &[char], style: Style) -> Vec<(Rc<Glyph>, usize)> {
        let eff = self.eff_face(style);
        // Glyph ids via the effective face's cmap (the same face GSUB indexes).
        let face = self.faces[eff]
            .as_ref()
            .unwrap_or_else(|| self.faces[0].as_ref().unwrap());
        let gids: Vec<u16> = text
            .iter()
            .map(|&c| face.glyph_index(c).unwrap_or(0))
            .collect();
        let shaped: Vec<(u16, u8)> = match self.shapers[eff].as_ref() {
            Some(sh) => sh.shape(&gids),
            None => gids.iter().map(|&g| (g, 1)).collect(),
        };
        let mut out = Vec::with_capacity(shaped.len());
        let mut src = 0usize;
        for (gid, span) in shaped {
            let span = span as usize;
            // Unchanged glyphs (and fallback chars, gid 0 in this face) go through
            // the full per-char path so the CJK/symbol fallback chain still works;
            // substitutions and ligatures rasterize by their shaped glyph id.
            let glyph = if (span == 1 && gid == gids[src]) || gid == 0 {
                self.glyph(text[src], style)
            } else {
                self.glyph_by_gid(gid, eff, style)
            };
            out.push((glyph, span));
            src += span;
        }
        out
    }
}

/// Whether `ch` is a Private Use Area scalar (BMP PUA or planes 15–16) —
/// where Nerd Fonts and friends park their icons.
fn is_private_use(ch: char) -> bool {
    matches!(ch as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x10_0000..=0x10_FFFD)
}

/// Contain-fit `g` into a `box_w × box_h` cell box anchored at the text
/// baseline: a glyph that already fits comes back untouched; an oversized
/// one is scaled down (nearest-neighbor, aspect preserved) and centered.
fn constrain_to_cell(g: Glyph, box_w: usize, box_h: usize, baseline: i32) -> Glyph {
    if g.width == 0 || g.height == 0 || box_w == 0 || box_h == 0 {
        return g;
    }
    // The cell box in glyph coordinates: x in [0, box_w), y (relative to the
    // baseline) in [-baseline, box_h - baseline).
    let fits = g.left >= 0
        && g.left as i64 + g.width as i64 <= box_w as i64
        && g.top >= -baseline
        && g.top as i64 + g.height as i64 <= (box_h as i64 - baseline as i64);
    if fits {
        return g;
    }
    let scale = (box_w as f32 / g.width as f32)
        .min(box_h as f32 / g.height as f32)
        .min(1.0);
    let (nw, nh) = (
        ((g.width as f32 * scale) as usize).clamp(1, box_w),
        ((g.height as f32 * scale) as usize).clamp(1, box_h),
    );
    let mut coverage = vec![0u8; nw * nh];
    for y in 0..nh {
        let sy = y * g.height / nh;
        for x in 0..nw {
            let sx = x * g.width / nw;
            coverage[y * nw + x] = g.coverage[sy * g.width + sx];
        }
    }
    Glyph {
        width: nw,
        height: nh,
        left: ((box_w - nw) / 2) as i32,
        top: -baseline + ((box_h - nh) / 2) as i32,
        coverage,
        color: None,
    }
}

/// Rasterize `ch` to a coverage bitmap (whitespace / unoutlined glyphs yield an
/// empty bitmap), via its glyph id. `ratio` is the font's own pixels-per-
/// font-unit scale (`pixel_size / units_per_em`); different faces can have
/// different `units_per_em`, so it's computed per face at each call site,
/// not stored globally.
fn rasterize(font: &Font, ratio: f32, ch: char) -> Glyph {
    match font.glyph_index(ch) {
        Some(id) => rasterize_id(font, ratio, id),
        None => Glyph::blank(),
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
pub(super) fn rasterize_id(font: &Font, ratio: f32, id: u16) -> Glyph {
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

/// Load a monospace font: the configured path (the `font` config key) if set
/// and readable, else `$RUSTY_TERM_FONT`, else the first hit from a list of
/// common system locations. `None` if nothing is found.
pub(crate) fn load_default_font(configured: Option<&std::path::Path>) -> Option<Vec<u8>> {
    if let Some(path) = configured
        && let Ok(bytes) = std::fs::read(path)
    {
        return Some(bytes);
    }
    if let Some(path) = std::env::var_os("RUSTY_TERM_FONT")
        && let Ok(bytes) = std::fs::read(&path)
    {
        return Some(bytes);
    }
    const CANDIDATES: &[&str] = &[
        "/usr/share/fonts/adwaita-mono-fonts/AdwaitaMono-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
        "C:\\Windows\\Fonts\\consola.ttf",
    ];
    CANDIDATES.iter().find_map(|p| std::fs::read(p).ok())
}

/// Load the full [`FontSet`]: the regular face (see [`load_default_font`]),
/// optional bold/italic/bold-italic faces (explicit config paths or filename-
/// derived siblings of the regular font), and a fallback chain (the
/// configured paths, in order, plus common system CJK/symbol fonts).
pub(crate) fn load_set(
    regular_path: Option<&std::path::Path>,
    bold: Option<&std::path::Path>,
    italic: Option<&std::path::Path>,
    bold_italic: Option<&std::path::Path>,
    fallback: &[std::path::PathBuf],
) -> Option<FontSet> {
    let regular = load_default_font(regular_path)?;
    let mut fb: Vec<Vec<u8>> = Vec::new();
    for p in fallback.iter().take(crate::config::FONT_FALLBACK_MAX) {
        match read_font_file(p) {
            Ok(b) => fb.push(b),
            Err(e) => eprintln!("rusty_term: font_fallback {}: {e}", p.display()),
        }
    }
    // Auto-discover an installed Nerd Fonts symbols companion (the unpatched
    // icons-only face): with it in the chain, any base font gets working
    // Powerline/devicon/codicon glyphs without a patched font or any config.
    // Explicit `font_fallback` entries still win (they come first, in order).
    if let Some(b) = find_nerd_symbols() {
        fb.push(b);
    }
    fb.extend(
        SYSTEM_FALLBACKS
            .iter()
            .filter_map(|p| std::fs::read(p).ok())
            .take(2),
    );
    let emoji = EMOJI_FONTS.iter().find_map(|p| std::fs::read(p).ok());
    Some(FontSet {
        regular,
        bold: load_variant(bold, regular_path, &["Bold", "bold"]),
        italic: load_variant(italic, regular_path, &["Italic", "Oblique", "italic"]),
        bold_italic: load_variant(bold_italic, regular_path, &["BoldItalic", "BoldOblique"]),
        fallback: fb,
        emoji,
    })
}

/// Largest font file read from a configured path.
const FONT_FILE_MAX: u64 = 64 << 20;

/// Read a configured font: a regular file no larger than [`FONT_FILE_MAX`], so
/// a FIFO, device or huge file can't hang or exhaust memory.
fn read_font_file(p: &std::path::Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a regular file".into());
    }
    if meta.len() > FONT_FILE_MAX {
        return Err(format!("larger than {} MiB", FONT_FILE_MAX >> 20));
    }
    std::fs::read(p).map_err(|e| e.to_string())
}

/// Whether the loader would accept a configured fallback font: the file is
/// read as [`load_set`] reads it, and its bytes must parse as a font, as
/// [`FontCache::new`] requires of every fallback it keeps. `Err` carries the
/// reason, one line.
pub(crate) fn fallback_usable(p: &std::path::Path) -> Result<(), String> {
    let bytes = read_font_file(p)?;
    Font::parse(&bytes)
        .map(|_| ())
        .map_err(|_| "not a usable font file".to_string())
}

/// Load a styled variant: the explicit `configured` path if readable, else a
/// sibling of `regular` whose name swaps "Regular" for, or appends, a `token`.
fn load_variant(
    configured: Option<&std::path::Path>,
    regular: Option<&std::path::Path>,
    tokens: &[&str],
) -> Option<Vec<u8>> {
    if let Some(b) = configured.and_then(|p| std::fs::read(p).ok()) {
        return Some(b);
    }
    let reg = regular?;
    let name = reg.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    for token in tokens {
        for cand in [
            stem.replace("Regular", token).replace("regular", token),
            format!("{stem}-{token}"),
        ] {
            if cand == stem {
                continue; // no substitution happened -> not a real variant name
            }
            if let Ok(b) = std::fs::read(reg.with_file_name(format!("{cand}.{ext}"))) {
                return Some(b);
            }
        }
    }
    None
}

/// Locate the Nerd Fonts "Symbols Nerd Font" companion, if installed: fixed
/// well-known paths first, then a shallow scan of the user/system font dirs
/// for its canonical file names (the `getnf`/package-manager installs land
/// under assorted subdirectory names, so the scan is one level deep).
fn find_nerd_symbols() -> Option<Vec<u8>> {
    const NAMES: [&str; 4] = [
        "SymbolsNerdFont-Regular.ttf",
        "SymbolsNerdFontMono-Regular.ttf",
        "Symbols Nerd Font.ttf",
        "Symbols Nerd Font Mono.ttf",
    ];
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(h) = &home {
        dirs.push(h.join(".local/share/fonts"));
        dirs.push(h.join("Library/Fonts")); // macOS user fonts
    }
    dirs.push("/usr/share/fonts/nerd-fonts".into());
    dirs.push("/usr/share/fonts/TTF".into());
    dirs.push("/usr/share/fonts/truetype".into());
    dirs.push("/usr/local/share/fonts".into());
    for dir in &dirs {
        for name in NAMES {
            if let Ok(b) = std::fs::read(dir.join(name)) {
                return Some(b);
            }
        }
        // One level of subdirectories (e.g. ~/.local/share/fonts/NerdFonts/).
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            for name in NAMES {
                if let Ok(b) = std::fs::read(path.join(name)) {
                    return Some(b);
                }
            }
        }
    }
    None
}

/// System fonts with broad CJK/symbol coverage, used to seed the fallback chain.
/// Well-known color-emoji font locations (CBDT on Linux/Windows, sbix on
/// macOS), tried in order.
const EMOJI_FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/google-noto-emoji/NotoColorEmoji.ttf",
    "C:\\Windows\\Fonts\\seguiemj.ttf",
    "/System/Library/Fonts/Apple Color Emoji.ttc",
];

const SYSTEM_FALLBACKS: &[&str] = &[
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/System/Library/Fonts/PingFang.ttc",
    "C:\\Windows\\Fonts\\msyh.ttc",
    "C:\\Windows\\Fonts\\segoeui.ttf",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifted_wide_icon_stays_inside_adjusted_cell() {
        // Natural 10 px cell, letter_spacing -2 and +8: a full-width icon,
        // shifted by the spacing offset first, must still end inside the box.
        for ls in [-2, 8] {
            let m = FontMetrics::new(1.0, ls);
            let (box_w, box_h, base) = m.apply(10, 20, 16);
            let icon = Glyph {
                width: 10,
                height: 12,
                left: m.glyph_dx(),
                top: -14,
                coverage: vec![255; 120],
                color: None,
            };
            let g = constrain_to_cell(icon, box_w, box_h, base);
            assert!(
                g.left >= 0 && g.left as usize + g.width <= box_w,
                "ls {ls}: left {} width {} box {box_w}",
                g.left,
                g.width
            );
        }
    }

    #[test]
    fn metrics_default_is_identity_and_clamps() {
        assert_eq!(FontMetrics::default().apply(9, 18, 14), (9, 18, 14));
        let m = FontMetrics::new(9.0, -50);
        assert_eq!((m.line_height, m.letter_spacing), (2.0, -2));
        let m = FontMetrics::new(0.0, 99);
        assert_eq!((m.line_height, m.letter_spacing), (0.8, 8));
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(FontMetrics::new(bad, 0).line_height, 1.0);
        }
    }

    #[test]
    fn font_file_reader_refuses_non_files() {
        assert!(read_font_file(std::path::Path::new("/dev/null")).is_err());
        assert!(read_font_file(std::path::Path::new("/")).is_err());
        assert!(read_font_file(std::path::Path::new("/nonexistent/f.ttf")).is_err());
    }

    #[test]
    fn metrics_scale_cell_and_centre_baseline() {
        let m = FontMetrics::new(1.5, 2);
        // h 20 -> 30 (+10): baseline moves down 5; w 9 -> 11.
        assert_eq!(m.apply(9, 20, 16), (11, 30, 21));
        // 0.8 of 20 -> 16 (-4): baseline moves up 2; w never below 1.
        assert_eq!(FontMetrics::new(0.8, -2).apply(2, 20, 16), (1, 16, 14));
    }

    #[test]
    fn bold_base_swaps_faces_only_when_bold_exists() {
        let set = FontSet {
            regular: vec![1],
            bold: Some(vec![2]),
            bold_italic: Some(vec![4]),
            italic: Some(vec![3]),
            ..FontSet::default()
        }
        .bold_base();
        assert_eq!((set.regular, set.italic), (vec![2], Some(vec![4])));
        let none = FontSet {
            regular: vec![1],
            ..FontSet::default()
        }
        .bold_base();
        assert_eq!(none.regular, vec![1]);
    }

    #[test]
    fn constrain_scales_oversized_pua_glyphs_and_leaves_fitting_ones() {
        // A glyph 3x the cell box shrinks to fit, centered, aspect kept.
        let big = Glyph {
            width: 30,
            height: 60,
            left: -4,
            top: -50,
            coverage: vec![255; 30 * 60],
            color: None,
        };
        let g = constrain_to_cell(big, 10, 20, 16);
        assert!(g.width <= 10 && g.height <= 20, "{}x{}", g.width, g.height);
        assert_eq!(g.height, 20, "limited by height (aspect 1:2 in a 1:2 box)");
        assert!(
            g.left >= 0 && g.left as usize + g.width <= 10,
            "centered inside"
        );
        assert!(
            g.top >= -16 && g.top + g.height as i32 <= 4,
            "inside the cell vertically"
        );
        assert!(g.coverage.iter().any(|&c| c != 0));
        // A fitting glyph passes through untouched.
        let ok = Glyph {
            width: 6,
            height: 10,
            left: 2,
            top: -12,
            coverage: vec![128; 60],
            color: None,
        };
        let g2 = constrain_to_cell(ok, 10, 20, 16);
        assert_eq!((g2.width, g2.height, g2.left, g2.top), (6, 10, 2, -12));
        // Degenerates don't panic.
        let _ = constrain_to_cell(Glyph::blank(), 10, 20, 16);
    }

    #[test]
    fn private_use_detection_covers_nerd_font_planes() {
        assert!(is_private_use('\u{E0A0}')); // Powerline branch symbol
        assert!(is_private_use('\u{F0001}')); // Material (NF v3, plane 15)
        assert!(!is_private_use('A'));
        assert!(!is_private_use('\u{2500}'));
    }

    #[test]
    fn real_font_metrics_and_glyphs() {
        // Uses a system font if one is present; skips cleanly otherwise so the
        // suite stays green on hosts without the candidate fonts.
        let Some(bytes) = load_default_font(None) else {
            eprintln!("no system monospace font found; skipping font integration test");
            return;
        };
        let mut fc = FontCache::new(
            FontSet {
                regular: bytes,
                ..Default::default()
            },
            18.0,
            false,
        )
        .expect("font parses");
        let (w, h) = fc.cell_size();
        assert!(w > 0 && h > 0, "cell size must be positive: {w}x{h}");
        assert!(fc.baseline() > 0);
        assert!(
            fc.glyph('M', Style::Regular).width > 0,
            "'M' should rasterize"
        );
        assert_eq!(
            fc.glyph(' ', Style::Regular).width,
            0,
            "space has no outline"
        );
        assert!(Rc::ptr_eq(
            &fc.glyph('M', Style::Regular),
            &fc.glyph('M', Style::Regular)
        ));
        // A missing variant face falls back to regular but caches per style.
        assert!(fc.glyph('M', Style::Bold).width > 0);
    }

    #[test]
    fn box_drawing_is_synthesized_and_emoji_degrades_without_a_font() {
        let Some(bytes) = load_default_font(None) else {
            return; // no system font on this host; covered by boxdraw's own tests
        };
        let mut fc = FontCache::new(
            FontSet {
                regular: bytes,
                ..Default::default()
            },
            18.0,
            false,
        )
        .expect("font parses");
        let (w, h) = fc.cell_size();
        // Box drawing comes from the synthesizer: exactly cell-sized, at the
        // cell origin — regardless of what the font provides.
        let g = fc.glyph('─', Style::Regular);
        assert_eq!((g.width, g.height), (w, h));
        assert_eq!((g.left, g.top), (0, -fc.baseline()));
        assert!(g.color.is_none());
        // With no emoji font loaded (FontSet::default has none), an emoji
        // scalar takes the ordinary rasterize path without panicking.
        let e = fc.glyph('\u{1F600}', Style::Regular);
        assert!(e.color.is_none());
    }
}
