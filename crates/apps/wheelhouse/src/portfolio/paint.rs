//! Paints the tab's rows into a pixmap under the strip: one raised panel, a
//! title, then rows scrolled by whole rows. App tabs are drawn in pixels
//! (Nano, 2026-12-07); colours are the chrome's, none is new.

use super::rows::{Row, Tone};
use rusty_term::gui::{Pixmap, Rect, Skin, UiText, Weight};

/// The strip above the view and the view's inset from it and the sides.
pub(super) const STRIP_H: f32 = 52.0;
pub(super) const INSET: f32 = 8.0;
const MARGIN: f32 = Skin::MARGIN;
const RADIUS: f32 = 9.0;
const TITLE_PX: f32 = 16.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const ROW_H: f32 = 48.0;
const HEAD_H: f32 = 40.0;

/// The view's size in px for a window `view` px wide and high at `s`.
pub(super) fn size(view: (f32, f32), s: f32) -> (usize, usize) {
    let w = (view.0 - 2.0 * INSET * s).max(1.0);
    let h = (view.1 - (STRIP_H + INSET) * s).max(1.0);
    (w.round() as usize, h.round() as usize)
}

/// How many rows fit a view of height `h` px at `s`.
pub(super) fn visible(h: usize, s: f32) -> usize {
    (((h as f32) - (HEAD_H + 2.0 * MARGIN) * s) / (ROW_H * s))
        .floor()
        .max(1.0) as usize
}

pub(super) fn paint(
    rows: &[Row],
    skip: usize,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    font: &mut UiText,
    view: (f32, f32),
) -> Pixmap {
    let (w, h) = size(view, s);
    let mut out = Pixmap::clear(w, h);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    out.fill(whole, RADIUS * s, c.base);
    out.border(whole, RADIUS * s, s, c.line);
    let (x, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let px = TITLE_PX * s;
    out.text(
        font,
        "Portfolio Intelligence",
        Weight::Medium,
        px,
        x,
        MARGIN * s + HEAD_H * s / 2.0 + font.centre_drop(px),
        c.text,
    );
    let top = (MARGIN + HEAD_H) * s;
    for (i, row) in rows.iter().skip(skip).take(visible(h, s)).enumerate() {
        let y = top + i as f32 * ROW_H * s;
        if row.picked {
            let bar = Rect {
                x: 6.0 * s,
                y: y - 2.0 * s,
                w: w as f32 - 12.0 * s,
                h: ROW_H * s - 4.0 * s,
            };
            out.fill(bar, 6.0 * s, c.raised);
        }
        let (name, rest) = match row.tone {
            Tone::Plain => (c.text, c.muted),
            Tone::Notice => (c.accent, c.muted),
            Tone::Dimmed => (c.dim, c.dim),
        };
        let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
        let title = font.fit(&row.title, Weight::Medium, npx, inner);
        out.text(
            font,
            &title,
            Weight::Medium,
            npx,
            x,
            y + 14.0 * s + font.centre_drop(npx),
            name,
        );
        if !row.detail.is_empty() {
            let detail = font.fit(&row.detail, Weight::Regular, spx, inner);
            out.text(
                font,
                &detail,
                Weight::Regular,
                spx,
                x,
                y + 34.0 * s + font.centre_drop(spx),
                rest,
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_never_collapses_and_visible_is_at_least_one() {
        assert_eq!(size((0.0, 0.0), 1.0), (1, 1));
        assert_eq!(visible(1, 1.0), 1);
        assert!(visible(600, 1.0) > 5);
    }
}
