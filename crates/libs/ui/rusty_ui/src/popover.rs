//! Floating things (card #1865): where a popover, menu or tooltip goes
//! relative to the control that opened it ([`place`]), and the tooltip
//! itself. Pure geometry and node builders; the caller keeps whether
//! anything is open and where its anchor is.

use crate::Skin;
use rusty_render::{Node, Rect, UiText, Weight};

const TIP_PX: f32 = 12.0;
const TIP_PAD_X: f32 = 8.0;
const TIP_PAD_Y: f32 = 4.0;
const TIP_RADIUS: f32 = 6.0;
const TIP_LINE: f32 = 16.0;

/// Which side of its anchor a floating box prefers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Below,
    Above,
    Right,
    Left,
}

impl Side {
    fn opposite(self) -> Self {
        match self {
            Side::Below => Side::Above,
            Side::Above => Side::Below,
            Side::Right => Side::Left,
            Side::Left => Side::Right,
        }
    }
}

/// Largest magnitude `place` accepts for any coordinate, size or gap. Far past
/// any screen, and small enough that sums of a few of them stay finite.
pub const MAX_COORD: f32 = 1.0e9;

fn sane(v: f32) -> bool {
    v.abs() <= MAX_COORD
}

/// A usable rect: every field within `MAX_COORD` (so also finite) and no
/// negative extent.
fn usable(r: Rect) -> bool {
    [r.x, r.y, r.w, r.h].into_iter().all(sane) && r.w >= 0.0 && r.h >= 0.0
}

/// Where a `size` box goes beside `anchor`, a `gap` away, inside `bounds`
/// (all in the same px). It takes `side` when it fits there, else the
/// opposite side when that fits, else whichever has more room; along the
/// other axis it starts at the anchor's start and slides back inside
/// `bounds`. A box larger than `bounds` is cut to it, so the result is
/// always inside `bounds`.
///
/// Contract: `anchor` and `bounds` need non-negative extents and every value
/// (positions, extents, `size`, `gap`) must be finite and within
/// [`MAX_COORD`] in magnitude. Anything else (NaN, infinity, a negative
/// extent, or a finite value too large to add safely) is unusable and gives
/// an empty rect at `bounds`' corner (each coordinate 0 when it is itself
/// unusable). A bad `gap` alone is treated as 0.
pub fn place(anchor: Rect, size: (f32, f32), bounds: Rect, side: Side, gap: f32) -> Rect {
    let clean = |v: f32| if sane(v) { v } else { 0.0 };
    let corner = |b: Rect| Rect {
        x: clean(b.x),
        y: clean(b.y),
        w: 0.0,
        h: 0.0,
    };
    if !usable(anchor) || !usable(bounds) || !sane(size.0) || !sane(size.1) {
        return corner(bounds);
    }
    let gap = if sane(gap) { gap.max(0.0) } else { 0.0 };
    let (w, h) = (
        size.0.clamp(0.0, bounds.w.max(0.0)),
        size.1.clamp(0.0, bounds.h.max(0.0)),
    );
    // The room on a side, and the box's origin there.
    let before = |s: Side| match s {
        Side::Below => bounds.y + bounds.h - (anchor.y + anchor.h + gap),
        Side::Above => anchor.y - gap - bounds.y,
        Side::Right => bounds.x + bounds.w - (anchor.x + anchor.w + gap),
        Side::Left => anchor.x - gap - bounds.x,
    };
    let need = |s: Side| match s {
        Side::Below | Side::Above => h,
        Side::Right | Side::Left => w,
    };
    let fits = |s: Side| before(s) >= need(s);
    let chosen =
        if fits(side) || (!fits(side.opposite()) && before(side) >= before(side.opposite())) {
            side
        } else {
            side.opposite()
        };
    let (x, y) = match chosen {
        Side::Below => (anchor.x, anchor.y + anchor.h + gap),
        Side::Above => (anchor.x, anchor.y - gap - h),
        Side::Right => (anchor.x + anchor.w + gap, anchor.y),
        Side::Left => (anchor.x - gap - w, anchor.y),
    };
    let inside = |v: f32, len: f32, lo: f32, extent: f32| v.clamp(lo, lo + (extent - len).max(0.0));
    Rect {
        x: inside(x, w, bounds.x, bounds.w),
        y: inside(y, h, bounds.y, bounds.h),
        w,
        h,
    }
}

/// A tooltip's parts at `max_w` (device px; not finite counts as 0): the text
/// that fits, the side pad (squeezed first when `max_w` is tiny) and the
/// size. Never wider than `max_w`.
fn tip(skin: Skin, font: &UiText, text: &str, max_w: f32) -> (String, f32, (f32, f32)) {
    let s = skin.scale;
    let max = if max_w.is_finite() {
        max_w.max(0.0)
    } else {
        0.0
    };
    let pad = (TIP_PAD_X * s).min(max / 2.0);
    let shown = fit(font, text, TIP_PX * s, max - 2.0 * pad);
    let w = font.width(&shown, Weight::Regular, TIP_PX * s) + 2.0 * pad;
    (shown, pad, (w, TIP_LINE * s + 2.0 * TIP_PAD_Y * s))
}

/// A tooltip's size in device px: `text` on one line, cut to `max_w`, never
/// wider than it.
pub fn tooltip_size(skin: Skin, font: &UiText, text: &str, max_w: f32) -> (f32, f32) {
    tip(skin, font, text, max_w).2
}

/// `text` cut with "…" to `room`; empty when even that does not fit.
fn fit(font: &UiText, text: &str, px: f32, room: f32) -> String {
    let cut = font.fit(text, Weight::Regular, px, room);
    if font.width(&cut, Weight::Regular, px) <= room {
        cut
    } else {
        String::new()
    }
}

/// A tooltip: `text` on one line in a small raised box with a line edge, at
/// the size [`tooltip_size`] gives for the same arguments, never wider than
/// `max_w`. Not a target: it never takes focus or a click.
///
/// Call sites: the label of a toolbar icon button and the full title of a
/// cut tab; put it with [`place`] under or beside its anchor.
pub fn tooltip(skin: Skin, font: &UiText, text: &str, max_w: f32) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let (shown, pad, (w, h)) = tip(skin, font, text, max_w);
    let side = || Node::row().width(pad);
    Node::row()
        .width(w)
        .height(h)
        .fill(c.raised, TIP_RADIUS * s)
        .border(s, c.line)
        .child(side())
        .child(Node::text(shown, Weight::Regular, TIP_PX * s, c.text))
        .child(side())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Item, Theme, compose};

    const B: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 400.0,
        h: 300.0,
    };

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn inside(a: Rect, b: Rect) -> bool {
        a.x >= b.x - 0.01
            && a.y >= b.y - 0.01
            && a.x + a.w <= b.x + b.w + 0.01
            && a.y + a.h <= b.y + b.h + 0.01
    }

    #[test]
    fn it_takes_the_preferred_side_when_it_fits() {
        let a = r(100.0, 100.0, 80.0, 28.0);
        assert_eq!(
            place(a, (120.0, 60.0), B, Side::Below, 4.0),
            r(100.0, 132.0, 120.0, 60.0)
        );
        assert_eq!(
            place(a, (120.0, 60.0), B, Side::Above, 4.0),
            r(100.0, 36.0, 120.0, 60.0)
        );
        assert_eq!(
            place(a, (50.0, 20.0), B, Side::Right, 4.0),
            r(184.0, 100.0, 50.0, 20.0)
        );
        assert_eq!(
            place(a, (50.0, 20.0), B, Side::Left, 4.0),
            r(46.0, 100.0, 50.0, 20.0)
        );
    }

    #[test]
    fn it_flips_when_the_preferred_side_is_short_and_the_other_fits() {
        let low = r(100.0, 250.0, 80.0, 28.0);
        let got = place(low, (120.0, 60.0), B, Side::Below, 4.0);
        assert_eq!(got, r(100.0, 186.0, 120.0, 60.0), "above");
        let high = r(100.0, 10.0, 80.0, 28.0);
        assert_eq!(
            place(high, (120.0, 60.0), B, Side::Above, 4.0).y,
            42.0,
            "below"
        );
    }

    #[test]
    fn with_no_side_fitting_it_takes_the_roomier_one_and_stays_inside() {
        let a = r(100.0, 130.0, 80.0, 28.0);
        let got = place(a, (120.0, 280.0), B, Side::Below, 4.0);
        assert!(inside(got, B), "{got:?}");
        assert_eq!(got.h, 280.0);
    }

    #[test]
    fn it_slides_back_inside_along_the_other_axis() {
        let a = r(350.0, 100.0, 40.0, 28.0);
        let got = place(a, (120.0, 40.0), B, Side::Below, 4.0);
        assert_eq!(got.x, 280.0);
        assert!(inside(got, B));
    }

    #[test]
    fn a_box_bigger_than_the_bounds_is_cut_to_them() {
        let got = place(
            r(10.0, 10.0, 20.0, 20.0),
            (900.0, 900.0),
            B,
            Side::Below,
            4.0,
        );
        assert_eq!(got, B);
    }

    #[test]
    fn bad_numbers_give_an_empty_rect_at_the_corner() {
        let a = r(10.0, 10.0, 20.0, 20.0);
        for (anchor, size, gap) in [
            (r(f32::NAN, 0.0, 1.0, 1.0), (10.0, 10.0), 4.0),
            (a, (f32::INFINITY, 10.0), 4.0),
            (a, (10.0, f32::NAN), 4.0),
        ] {
            let got = place(anchor, size, B, Side::Below, gap);
            assert_eq!((got.w, got.h), (0.0, 0.0));
            assert!(inside(got, B));
        }
        // A bad gap is no gap, not a bad box.
        assert_eq!(place(a, (10.0, 10.0), B, Side::Below, f32::NAN).y, 30.0);
        // Bad bounds too.
        let nan = r(f32::NAN, 0.0, 1.0, 1.0);
        let got = place(a, (10.0, 10.0), nan, Side::Below, 4.0);
        assert_eq!((got.w, got.h), (0.0, 0.0));
    }

    #[test]
    fn extreme_or_negative_geometry_is_unusable_not_overflowing() {
        let a = r(10.0, 10.0, 20.0, 20.0);
        let big = f32::MAX;
        let cases = [
            (r(big, 0.0, big, 1.0), B, (10.0, 10.0)),
            (a, r(big, big, big, big), (10.0, 10.0)),
            (a, r(0.0, 0.0, -50.0, 100.0), (10.0, 10.0)),
            (r(0.0, 0.0, 5.0, -1.0), B, (10.0, 10.0)),
            (a, B, (big, 10.0)),
            (a, B, (10.0, 2.0 * MAX_COORD)),
        ];
        for (i, (anchor, bounds, size)) in cases.into_iter().enumerate() {
            let got = place(anchor, size, bounds, Side::Below, 4.0);
            assert!(
                [got.x, got.y, got.w, got.h].iter().all(|v| v.is_finite()),
                "case {i}"
            );
            assert_eq!((got.w, got.h), (0.0, 0.0), "case {i}");
        }
        // A huge gap is no gap; the box stays finite and inside.
        let got = place(a, (10.0, 10.0), B, Side::Below, big);
        assert_eq!(got.y, 30.0);
        // The documented limit itself is still usable.
        let edge = r(-MAX_COORD / 2.0, -MAX_COORD / 2.0, MAX_COORD, MAX_COORD);
        let got = place(a, (10.0, 10.0), edge, Side::Below, 4.0);
        assert_eq!((got.w, got.h), (10.0, 10.0));
    }

    #[test]
    fn a_tooltip_is_its_size_and_no_target_and_cut_to_its_max() {
        let c = Chrome::from_theme(&Theme::default());
        let font = UiText::embedded().expect("fonts");
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            let (w, h) = tooltip_size(skin, &font, "Save all", 300.0 * s);
            let f = compose(
                &Node::column().child(tooltip(skin, &font, "Save all", 300.0 * s)),
                r(0.0, 0.0, 400.0 * s, 100.0 * s),
                &font,
            );
            assert!(f.hits.is_empty() && f.focus.is_empty());
            let boxed = f.scene.items.iter().find_map(|i| match i {
                Item::Quad { rect, .. } => Some(*rect),
                _ => None,
            });
            let q = boxed.expect("box");
            assert!(
                (q.w - w).abs() < 0.01 && (q.h - h).abs() < 0.01,
                "{q:?} vs {w}x{h}"
            );

            let long = "A very long tooltip that has to be cut to the width it is given";
            let (lw, _) = tooltip_size(skin, &font, long, 120.0 * s);
            assert!(lw <= 120.0 * s + 0.01, "{lw}");
            let g = compose(
                &Node::column().child(tooltip(skin, &font, long, 120.0 * s)),
                r(0.0, 0.0, 400.0 * s, 100.0 * s),
                &font,
            );
            let cut = g.scene.items.iter().find_map(|i| match i {
                Item::Text(t) => Some(t.text.clone()),
                _ => None,
            });
            assert!(cut.expect("text").ends_with('…'));
        }
    }

    #[test]
    fn a_tiny_maximum_squeezes_the_pad_and_never_exceeds_it() {
        let c = Chrome::from_theme(&Theme::default());
        let font = UiText::embedded().expect("fonts");
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            for max in [
                0.0,
                8.0 * s,
                16.0 * s,
                20.0 * s,
                -3.0,
                f32::NAN,
                f32::INFINITY,
            ] {
                let (w, _) = tooltip_size(skin, &font, "Save", max);
                let cap = if max.is_finite() { max.max(0.0) } else { 0.0 };
                assert!(w <= cap + 0.01, "{max}: {w}");
                let f = compose(
                    &Node::column().child(tooltip(skin, &font, "Save", max)),
                    r(0.0, 0.0, 400.0 * s, 100.0 * s),
                    &font,
                );
                let wide = f.scene.items.iter().any(|i| match i {
                    Item::Quad { rect, .. } | Item::Border { rect, .. } => rect.w > cap + 0.01,
                    _ => false,
                });
                assert!(!wide, "{max}");
            }
        }
    }
}
