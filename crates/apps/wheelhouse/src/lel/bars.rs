//! The glass bars of the Let Em Loose tab (card #1948, D1132, D1163).
//!
//! The tab paints straight onto a pixmap, so its glass is a hybrid: each bar
//! (the stages strip and the three panel headings) is one small scene, the
//! accent wash under a chrome-glass bar, drawn by the shared [`Raster`] (GPU
//! with a CPU fallback) and copied in under the text. Rows and bodies stay
//! on the plain pixmap painter, opaque. A bar has no text of its own, so one
//! rendering serves every bar of its size until the chrome or scale changes.

use crate::glass::{Raster, bar_material};
use rusty_term::gui::{Chrome, Node, Pixmap, Rect, UiText, compose};

/// The corner of a bar, in px at scale 1.
const RADIUS: f32 = 8.0;

/// How many sizes are kept. A frame needs the strip and three headings, so
/// a resize drops the oldest sizes instead of keeping every width it passes.
const KEPT: usize = 8;

/// What a bar was drawn for: any change drops the cache.
type Look = (Chrome, f32);

/// The bars drawn for one look, by size in px.
type Drawn = (Look, Vec<((usize, usize), Pixmap)>);

/// Renders and remembers the glass bars of one tab.
pub(crate) struct Bars {
    raster: Raster,
    drawn: Option<Drawn>,
}

impl Bars {
    /// Bars drawn by `raster`; `None` when it has no glass (the plain tab).
    pub(crate) fn new(raster: Raster) -> Option<Self> {
        raster.glass()?;
        Some(Self {
            raster,
            drawn: None,
        })
    }

    /// Forgets every bar drawn, as when the tab closes.
    pub(crate) fn clear(&mut self) {
        self.drawn = None;
    }

    /// Lays the bar for `r` onto `out`, drawing it first if it is new.
    pub(crate) fn lay(
        &mut self,
        out: &mut Pixmap,
        look: (&Chrome, f32),
        r: Rect,
        font: &mut UiText,
    ) {
        let size = (r.w.round() as usize, r.h.round() as usize);
        let at = (r.x.round().max(0.0) as usize, r.y.round().max(0.0) as usize);
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        blit(out, self.bar(look, size, font), at);
    }

    /// The bar `size` px wide and high: wash and glass, shaped by the flags
    /// (opaque under reduced transparency or increased contrast).
    pub(crate) fn bar(
        &mut self,
        look: (&Chrome, f32),
        size: (usize, usize),
        font: &mut UiText,
    ) -> &Pixmap {
        let (c, s) = look;
        if !matches!(&self.drawn, Some(((d, ds), _)) if d == c && *ds == s) {
            self.drawn = Some(((*c, s), Vec::new()));
        }
        let at = match self
            .drawn
            .as_ref()
            .and_then(|(_, bars)| bars.iter().position(|(z, _)| *z == size))
        {
            Some(at) => at,
            None => {
                let pixmap = self.draw(c, s, size, font);
                let (_, bars) = self.drawn.as_mut().expect("set above");
                if bars.len() >= KEPT {
                    bars.remove(0);
                }
                bars.push((size, pixmap));
                bars.len() - 1
            }
        };
        &self.drawn.as_ref().expect("set above").1[at].1
    }

    fn draw(&mut self, c: &Chrome, s: f32, (w, h): (usize, usize), font: &mut UiText) -> Pixmap {
        let flags = self.raster.glass().unwrap_or_default();
        let (wf, hf) = (w as f32, h as f32);
        let radius = (RADIUS * s).min(hf / 2.0);
        let bar = Node::row().width(wf).height(hf);
        let node = c.on_glass(bar, Some(bar_material(c, flags)), radius, (wf, hf), None);
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: wf,
            h: hf,
        };
        let frame = compose(&node, bounds, font);
        self.raster.paint(&frame.scene, (w, h), font)
    }
}

/// Copies `bar` onto `out` with its top left at `(x, y)`, leaving `out`
/// as it was where the bar is clear (the corners of an opaque bar).
pub(super) fn blit(out: &mut Pixmap, bar: &Pixmap, (x, y): (usize, usize)) {
    let clear = Pixmap::clear(1, 1).pixels()[0];
    let (ow, oh) = (out.width, out.height);
    let w = bar.width.min(ow.saturating_sub(x));
    let h = bar.height.min(oh.saturating_sub(y));
    if w == 0 || h == 0 {
        return;
    }
    let pixels = out.pixels_mut();
    for row in 0..h {
        let src = &bar.pixels()[row * bar.width..row * bar.width + w];
        let dst = &mut pixels[(y + row) * ow + x..(y + row) * ow + x + w];
        for (d, &p) in dst.iter_mut().zip(src) {
            if p != clear {
                *d = p;
            }
        }
    }
}

/// Lays a bar over a rectangle of a pixmap: what [`super::view::paint`] asks
/// of a glass tab, before it draws the text on top.
pub(super) type Draw<'a> = dyn FnMut(&mut Pixmap, Rect, &mut UiText) + 'a;

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_board_ui::Flags;

    fn chrome() -> Chrome {
        Chrome::from_theme(&rusty_term::core::Theme::default())
    }

    fn cpu(flags: Flags) -> Bars {
        let raster = Raster::new("test", flags)
            .with_glass(Some(flags))
            .without_gpu();
        Bars::new(raster).expect("glass")
    }

    #[test]
    fn a_tab_without_glass_has_no_bars() {
        let raster = Raster::new("test", Flags::default()).with_glass(None);
        assert!(Bars::new(raster).is_none());
    }

    #[test]
    fn a_bar_is_its_size_and_is_drawn_once_per_look() {
        let mut bars = cpu(Flags::default());
        let mut font = UiText::embedded().expect("fonts");
        let c = chrome();
        let bar = bars.bar((&c, 1.0), (120, 24), &mut font).clone();
        assert_eq!((bar.width, bar.height), (120, 24));
        let again = bars.bar((&c, 1.0), (120, 24), &mut font);
        assert_eq!(again.pixels(), bar.pixels());
        assert_eq!(bars.drawn.as_ref().map(|(_, b)| b.len()), Some(1));
        bars.bar((&c, 2.0), (120, 24), &mut font);
        assert_eq!(
            bars.drawn.as_ref().map(|(_, b)| b.len()),
            Some(1),
            "new scale, new cache"
        );
    }

    #[test]
    fn reduced_transparency_changes_the_bar() {
        let mut font = UiText::embedded().expect("fonts");
        let c = chrome();
        let glass = cpu(Flags::default())
            .bar((&c, 1.0), (160, 28), &mut font)
            .clone();
        let opaque = cpu(Flags {
            reduce_transparency: true,
            ..Flags::default()
        })
        .bar((&c, 1.0), (160, 28), &mut font)
        .clone();
        assert_ne!(glass.pixels(), opaque.pixels());
    }

    /// Text drawn on a bar holds 4.5:1 over every pixel of it, thin fill
    /// included, at both scales and under the opaque accessibility flags.
    #[test]
    fn text_on_a_bar_holds_the_floor_over_every_pixel() {
        let mut font = UiText::embedded().expect("fonts");
        let c = chrome();
        let reduced = Flags {
            reduce_transparency: true,
            ..Flags::default()
        };
        let contrast = Flags {
            high_contrast: true,
            ..Flags::default()
        };
        for flags in [Flags::default(), reduced, contrast] {
            for scale in [1.0, 2.0] {
                let bar = cpu(flags)
                    .bar((&c, scale), (400, (28.0 * scale) as usize), &mut font)
                    .clone();
                // The middle row, clear of the rounded ends: where text sits.
                let mid = bar.height / 2;
                let edge = (12.0 * scale) as usize;
                let row = &bar.pixels()[mid * bar.width + edge..(mid + 1) * bar.width - edge];
                let worst = row
                    .iter()
                    .map(|&p| rusty_term::core::contrast_ratio(c.text, p & 0xFF_FFFF))
                    .fold(f32::MAX, f32::min);
                assert!(worst >= 4.5, "{flags:?} at {scale}x: {worst}");
            }
        }
    }

    #[test]
    fn a_resize_keeps_a_bounded_set_of_bars() {
        let mut bars = cpu(Flags::default());
        let mut font = UiText::embedded().expect("fonts");
        let c = chrome();
        for w in 40..360 {
            bars.bar((&c, 1.0), (w, 20), &mut font);
            let kept = bars.drawn.as_ref().map_or(0, |(_, b)| b.len());
            assert!(kept <= KEPT, "{kept} kept at width {w}");
        }
        let (_, kept) = bars.drawn.as_ref().expect("drawn");
        assert_eq!(kept.len(), KEPT);
        bars.clear();
        assert!(bars.drawn.is_none(), "a closed tab keeps no bars");
        bars.bar((&c, 1.0), (359, 20), &mut font);
        let (_, kept) = bars.drawn.as_ref().expect("drawn");
        assert_eq!(kept.last().map(|(z, _)| *z), Some((359, 20)));
        // The sizes of one frame stay drawn between frames.
        let first = bars.bar((&c, 1.0), (359, 20), &mut font).pixels().to_vec();
        assert_eq!(bars.bar((&c, 1.0), (359, 20), &mut font).pixels(), first);
    }

    #[test]
    fn a_blit_off_screen_or_into_a_tiny_pixmap_changes_nothing_and_does_not_panic() {
        let bar = Pixmap::new(6, 6, 0xFFAA_BBCC);
        for (w, h, at) in [
            (10, 10, (10, 0)),
            (10, 10, (50, 3)),
            (10, 10, (3, 10)),
            (10, 10, (3, 90)),
            (10, 10, (usize::MAX, usize::MAX)),
            (0, 0, (0, 0)),
            (1, 1, (0, 0)),
            (3, 1, (2, 0)),
        ] {
            let mut out = Pixmap::new(w, h, 0xFF11_2233);
            blit(&mut out, &bar, at);
            let lit = out.pixels().iter().filter(|&&p| p == 0xFFAA_BBCC).count();
            let inside = w.saturating_sub(at.0).min(6) * h.saturating_sub(at.1).min(6);
            assert_eq!(lit, inside, "{w}x{h} at {at:?}");
        }
    }

    #[test]
    fn a_blit_keeps_what_is_under_a_clear_corner_and_stays_in_bounds() {
        let mut out = Pixmap::new(10, 10, 0xFF11_2233);
        let mut bar = Pixmap::clear(6, 6);
        bar.pixels_mut()[7] = 0xFFAA_BBCC;
        blit(&mut out, &bar, (8, 8));
        assert_eq!(out.pixels()[0], 0xFF11_2233);
        assert_eq!(out.pixels()[9 * 10 + 9], 0xFFAA_BBCC);
        assert_eq!(out.pixels().len(), 100);
    }
}
