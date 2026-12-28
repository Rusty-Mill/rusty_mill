//! Proportional interface text: the chrome's Instrument Sans (gui-design D6,
//! D59), drawn at pixel positions rather than on the cell grid.
//!
//! The faces are static instances of the OFL variable font at weights 400
//! and 500 (gui-design D46), embedded so the chrome looks the same on every
//! machine; see `assets/fonts/README.md`. Glyphs are placed on whole pixels
//! and not kerned: at 13 px the difference is under a pixel per pair.

use std::collections::HashMap;
use std::rc::Rc;

use rusty_font::Font;

use crate::glyph::{Glyph, rasterize_id};

const REGULAR: &[u8] = include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf");
const MEDIUM: &[u8] = include_bytes!("../assets/fonts/InstrumentSans-Medium.ttf");
const ITALIC: &[u8] = include_bytes!("../assets/fonts/InstrumentSans-Italic.ttf");
const MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");

/// The face a run of text is drawn in: the interface font's two weights
/// (gui-design D46), its italic, and the monospace face for code (D6, D1277).
/// Named `Weight` because it began as the weight selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    /// Instrument Sans 400.
    Regular,
    /// Instrument Sans 500; also what "bold" means.
    Medium,
    /// Instrument Sans Italic 400.
    Italic,
    /// JetBrains Mono 400, Latin, punctuation, arrows and box drawing; a
    /// character it lacks shows as its missing-glyph box.
    Mono,
}

/// A glyph placed on a line: `x` is its pen position from the line's start.
pub struct Placed {
    pub x: i32,
    pub glyph: Rc<Glyph>,
}

/// The interface font, with a cache of the glyphs drawn so far.
pub struct UiText {
    regular: Font,
    medium: Font,
    italic: Font,
    mono: Font,
    /// Keyed by weight, glyph id and size in 1/64 px.
    cache: HashMap<(Weight, u16, u32), Rc<Glyph>>,
}

impl UiText {
    /// The embedded faces; `None` only if the build embedded a broken file.
    pub fn embedded() -> Option<Self> {
        Self::from_faces(REGULAR, MEDIUM, ITALIC, MONO)
    }

    /// The faces from their TrueType bytes: a host that fetches the font
    /// files (the browser page) and never calls [`UiText::embedded`] does not
    /// carry the embedded copies. `None` if either does not parse. Italic
    /// and mono draw in the regular face: a host that fetches two files
    /// keeps working, and uses [`UiText::from_faces`] to get all four.
    pub fn from_bytes(regular: &[u8], medium: &[u8]) -> Option<Self> {
        Self::from_faces(regular, medium, regular, regular)
    }

    /// All four faces from their TrueType bytes. `None` if one does not parse.
    pub fn from_faces(regular: &[u8], medium: &[u8], italic: &[u8], mono: &[u8]) -> Option<Self> {
        Some(Self {
            regular: Font::parse(regular).ok()?,
            medium: Font::parse(medium).ok()?,
            italic: Font::parse(italic).ok()?,
            mono: Font::parse(mono).ok()?,
            cache: HashMap::new(),
        })
    }

    fn face(&self, weight: Weight) -> &Font {
        match weight {
            Weight::Regular => &self.regular,
            Weight::Medium => &self.medium,
            Weight::Italic => &self.italic,
            Weight::Mono => &self.mono,
        }
    }

    /// Pixels per font unit at `px`.
    fn ratio(&self, weight: Weight, px: f32) -> f32 {
        px / f32::from(self.face(weight).units_per_em().max(1))
    }

    /// Glyph ids and advances (px) of `s`; a character the font lacks shows
    /// as its missing-glyph box.
    fn run<'a>(
        &'a self,
        s: &'a str,
        weight: Weight,
        px: f32,
    ) -> impl Iterator<Item = (u16, f32)> + 'a {
        let face = self.face(weight);
        let ratio = self.ratio(weight, px);
        s.chars().map(move |c| {
            let id = face.glyph_index(c).unwrap_or(0);
            (id, f32::from(face.advance_width(id)) * ratio)
        })
    }

    /// Whether the interface font has a glyph for `c`.
    pub fn covers(&self, c: char) -> bool {
        self.regular.glyph_index(c).is_some()
    }

    /// Width of `s` in px.
    pub fn width(&self, s: &str, weight: Weight, px: f32) -> f32 {
        self.run(s, weight, px).map(|(_, a)| a).sum()
    }

    /// Px from a line's middle down to its baseline, so the capitals sit
    /// centred on it: half the cap height.
    pub fn centre_drop(&self, px: f32) -> f32 {
        let face = &self.regular;
        let cap = face
            .glyph_index('H')
            .and_then(|id| face.glyph_outline(id))
            .map_or(0.7 * f32::from(face.units_per_em()), |o| o.max_y as f32);
        cap * self.ratio(Weight::Regular, px) / 2.0
    }

    /// `s` cut to fit `max` px, ending in "…" when it was cut.
    pub fn fit(&self, s: &str, weight: Weight, px: f32, max: f32) -> String {
        if self.width(s, weight, px) <= max {
            return s.to_owned();
        }
        let room = max - self.width("…", weight, px);
        let mut used = 0.0;
        let mut out = String::new();
        for (c, (_, advance)) in s.chars().zip(self.run(s, weight, px)) {
            if used + advance > room {
                break;
            }
            used += advance;
            out.push(c);
        }
        out.push('…');
        out
    }

    /// `s` cut to fit `max` px from its start, beginning with "…" when it
    /// was cut, so a path keeps its last folders.
    pub fn fit_tail(&self, s: &str, weight: Weight, px: f32, max: f32) -> String {
        if self.width(s, weight, px) <= max {
            return s.to_owned();
        }
        let room = max - self.width("…", weight, px);
        let advances: Vec<f32> = self.run(s, weight, px).map(|(_, a)| a).collect();
        let mut used = 0.0;
        let mut start = s.len();
        for ((at, _), advance) in s.char_indices().rev().zip(advances.iter().rev()) {
            if used + advance > room {
                break;
            }
            used += advance;
            start = at;
        }
        format!("…{}", &s[start..])
    }

    /// `s`'s glyphs, each placed at its pen position from 0.
    pub fn layout(&mut self, s: &str, weight: Weight, px: f32) -> Vec<Placed> {
        let ratio = self.ratio(weight, px);
        let size = (px * 64.0).round() as u32;
        let run: Vec<(u16, f32)> = self.run(s, weight, px).collect();
        let mut pen = 0.0f32;
        let mut out = Vec::with_capacity(run.len());
        for (id, advance) in run {
            // Borrow the face and the cache as disjoint fields.
            let face = match weight {
                Weight::Regular => &self.regular,
                Weight::Medium => &self.medium,
                Weight::Italic => &self.italic,
                Weight::Mono => &self.mono,
            };
            let glyph = self
                .cache
                .entry((weight, id, size))
                .or_insert_with(|| Rc::new(rasterize_id(face, ratio, id)))
                .clone();
            out.push(Placed {
                x: pen.round() as i32,
                glyph,
            });
            pen += advance;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{UiText, Weight};

    fn text() -> UiText {
        UiText::embedded().expect("the embedded faces parse")
    }

    #[test]
    fn the_embedded_faces_are_proportional() {
        let t = text();
        let (i, m) = (
            t.width("i", Weight::Regular, 13.0),
            t.width("m", Weight::Regular, 13.0),
        );
        assert!(m > 2.0 * i, "m {m} is much wider than i {i}");
    }

    #[test]
    fn mono_is_fixed_pitch_and_wider_than_proportional_i() {
        let t = text();
        let mono = |c: &str| t.width(c, Weight::Mono, 13.0);
        assert_eq!(mono("i"), mono("m"), "every mono glyph has one advance");
        assert!(mono("i") > t.width("i", Weight::Regular, 13.0));
    }

    #[test]
    fn mono_draws_the_missing_glyph_box_outside_its_subset() {
        let mut t = text();
        let g = t.layout("漢", Weight::Mono, 16.0);
        assert!(
            g[0].glyph.coverage.iter().any(|&c| c > 0),
            "glyph 0 must have an outline"
        );
    }

    #[test]
    fn each_face_rasterizes_distinct_glyphs() {
        let mut t = text();
        let mut ink = |w| {
            let g = t.layout("a", w, 16.0);
            g[0].glyph.coverage.clone()
        };
        let (r, i, m) = (ink(Weight::Regular), ink(Weight::Italic), ink(Weight::Mono));
        assert!(r != i && r != m && i != m);
    }

    #[test]
    fn two_file_hosts_get_regular_for_italic_and_mono() {
        let (regular, medium) = (
            include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf"),
            include_bytes!("../assets/fonts/InstrumentSans-Medium.ttf"),
        );
        let t = UiText::from_bytes(regular, medium).expect("parse");
        for w in [Weight::Italic, Weight::Mono] {
            assert_eq!(
                t.width("Hello", w, 13.0),
                t.width("Hello", Weight::Regular, 13.0)
            );
        }
        assert!(UiText::from_faces(regular, medium, b"no", regular).is_none());
    }

    #[test]
    fn faces_from_bytes_measure_like_the_embedded_ones() {
        let (regular, medium) = (
            include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf"),
            include_bytes!("../assets/fonts/InstrumentSans-Medium.ttf"),
        );
        let (a, b) = (text(), UiText::from_bytes(regular, medium).expect("parse"));
        for weight in [Weight::Regular, Weight::Medium] {
            assert_eq!(
                a.width("Mill Board", weight, 13.0),
                b.width("Mill Board", weight, 13.0)
            );
        }
    }

    #[test]
    fn bytes_that_are_not_a_font_are_refused() {
        assert!(UiText::from_bytes(b"not a font", b"nor this").is_none());
        let ok = include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf");
        assert!(
            UiText::from_bytes(ok, &[]).is_none(),
            "both faces must parse"
        );
    }

    #[test]
    fn medium_is_wider_than_regular() {
        let t = text();
        let s = "rusty_mill";
        assert!(t.width(s, Weight::Medium, 13.0) > t.width(s, Weight::Regular, 13.0));
    }

    #[test]
    fn width_scales_with_size() {
        let t = text();
        let (a, b) = (
            t.width("build", Weight::Regular, 13.0),
            t.width("build", Weight::Regular, 26.0),
        );
        assert!((b - 2.0 * a).abs() < 0.01);
    }

    #[test]
    fn fit_keeps_what_fits_and_cuts_the_rest() {
        let t = text();
        assert_eq!(t.fit("build", Weight::Regular, 13.0, 500.0), "build");
        let cut = t.fit("a rather long window name", Weight::Regular, 13.0, 60.0);
        assert!(cut.ends_with('…'), "{cut}");
        assert!(t.width(&cut, Weight::Regular, 13.0) <= 60.0);
    }

    #[test]
    fn fit_tail_keeps_the_end() {
        let t = text();
        assert_eq!(t.fit_tail("~/src", Weight::Medium, 13.0, 500.0), "~/src");
        let cut = t.fit_tail("~/src/github/rusty_mill", Weight::Medium, 13.0, 90.0);
        assert!(cut.starts_with('…') && cut.ends_with("rusty_mill"), "{cut}");
        assert!(t.width(&cut, Weight::Medium, 13.0) <= 90.0);
    }

    #[test]
    fn layout_places_glyphs_left_to_right_with_ink() {
        let mut t = text();
        let placed = t.layout("Ab", Weight::Medium, 13.0);
        assert_eq!(placed.len(), 2);
        assert!(placed[1].x > placed[0].x);
        assert!(
            placed
                .iter()
                .all(|p| p.glyph.coverage.iter().any(|&c| c > 0))
        );
    }

    #[test]
    fn capitals_centre_about_half_their_height_below_the_middle() {
        let drop = text().centre_drop(13.0);
        assert!((4.0..5.5).contains(&drop), "{drop}");
    }
}
