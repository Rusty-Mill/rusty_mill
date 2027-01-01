//! An overlay layer (card #1865): content floating over a view, with a
//! click-catching scrim behind it. The layer is its own tree: the caller
//! composes it separately from the view and routes input to it alone while
//! it is open, which is the focus trap: Tab and Shift-Tab wrap inside the
//! layer's own targets and nothing of the view behind can be reached or
//! activated. Pure node building; the caller keeps whether a layer is open.

use rusty_render::{Frame, Id, Node, Rect, UiText, compose};

/// A layer `bounds` px big (the view's size): `content` in the box `at`
/// (where [`place`](crate::place) put it, in the same px; held inside
/// `bounds`, content larger than it is clipped, painting and hits), over a
/// scrim that fills `bounds` and is one hit target `scrim_id` (not focusable):
/// a click outside the content lands on it, which is the caller's cue to
/// close the layer. The scrim paints nothing, so the view shows through (a
/// popover or menu); dimming a modal needs a translucent fill, which the
/// renderer's `0xRRGGBB` quads do not have, and follows with it. Content in a
/// box with no area is dropped, so a hidden control is not in the tab order.
/// Bounds that are not finite are an empty box.
///
/// Content taller than its box scrolls (for a layer that does not, see [`layer`]): the box is a scroll box with id
/// `scroll.0` at offset `scroll.1` px, so a wheel turn over it routes as
/// `Act::Scroll` to that id (it must not clash with another id in the layer).
/// It is also the content box's one hit target (not focusable, under the
/// content's own targets): a click on its blank parts, a dialog's padding or
/// a menu's rule, lands on it, not on the scrim, and the caller ignores it.
/// The caller keeps the offset, adds the turn to it, and passes it through
/// [`settle`], which clamps it and brings the focused control into view.
/// Content wider than the box is clipped.
///
/// The renderer lists a control the box hides as a focus target. Route a
/// layer that cannot scroll through [`reachable`]. A scrolling layer routes
/// the raw frame, so Tab can land on a hidden control, and calls [`settle`]
/// with the focus owner after each key, which scrolls it into view.
///
/// To close it restore the focus the view had before: `Focus` is `Copy`, so
/// keep a copy when opening.
///
/// Call sites: the select menu under its trigger and the dialog centred over
/// the view.
pub fn layer_scroll(
    bounds: (f32, f32),
    at: Rect,
    scrim_id: Id,
    scroll: (Id, f32),
    content: Node,
) -> Node {
    let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (bw, bh) = (clean(bounds.0), clean(bounds.1));
    let outer = Node::stack().width(bw).height(bh);
    if bw == 0.0 || bh == 0.0 {
        return outer;
    }
    let outer = outer.child(Node::row().id(scrim_id));
    // The box held inside the bounds; none of it when `at` is bad.
    let ok = [at.x, at.y, at.w, at.h].iter().all(|v| v.is_finite());
    let (x, y) = (clean(at.x).min(bw), clean(at.y).min(bh));
    let (w, h) = (
        if ok { clean(at.w).min(bw - x) } else { 0.0 },
        if ok { clean(at.h).min(bh - y) } else { 0.0 },
    );
    if w <= 0.0 || h <= 0.0 {
        return outer;
    }
    // A scroll box clips painting and hits to its rect (a stack does not).
    // NaN counts as 0; the caller's `settle` keeps the offset in range.
    let offset = if scroll.1.is_nan() {
        0.0
    } else {
        scroll.1.max(0.0)
    };
    outer.child(
        Node::stack()
            .inset(x, y, bw - x - w, bh - y - h)
            .child(Node::column().id(scroll.0).scroll(offset).child(content)),
    )
}

/// [`layer_scroll`] without scrolling, the signature before card #2026: the
/// content box is one hit target `panel_id` (a wheel turn over it routes to
/// that id too, which the caller ignores) and content taller than it is
/// clipped at offset 0. Route it through [`reachable`]. Prefer `layer_scroll`
/// for a menu or dialog that can outgrow its box.
pub fn layer(bounds: (f32, f32), at: Rect, scrim_id: Id, panel_id: Id, content: Node) -> Node {
    layer_scroll(bounds, at, scrim_id, (panel_id, 0.0), content)
}

/// How tall `settle` lays content out; content taller than this scrolls to here
/// at most. f32 keeps whole pixels to about 16 million.
const PROBE_H: f32 = 1e7;

/// The scroll offset for a layer's `content` in a box `width` x `view_h` px:
/// `offset` (NaN is 0) clamped into `0..=content height - view_h`, then moved
/// the least that shows the whole of control `focus`, if it is given and in
/// the content (one taller than the view shows its top). Lays `content` out
/// itself, so it sees controls the box hides; `content` must not use
/// `Id::MAX`, and is measured up to 10 000 000 px tall.
pub fn settle(
    content: &Node,
    font: &UiText,
    width: f32,
    view_h: f32,
    offset: f32,
    focus: Option<Id>,
) -> f32 {
    // A scroll column like `layer_scroll`'s, so a growing root is not stretched.
    let probe = Node::column()
        .scroll(0.0)
        .child(content.clone())
        .child(Node::row().id(Id::MAX).height(1.0));
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        w: width,
        h: PROBE_H,
    };
    let frame = compose(&probe, bounds, font);
    let rect = |id| frame.hits.iter().find(|h| h.id == id).map(|h| h.rect);
    // A sentinel clipped away means the content is past the probe: scroll to its end.
    let top = rect(Id::MAX).map_or(PROBE_H, |r| r.y);
    let max = (top - view_h).max(0.0);
    let mut at = if offset.is_nan() { 0.0 } else { offset }.clamp(0.0, max);
    if let Some(r) = focus.and_then(rect) {
        if r.y < at || r.h > view_h {
            at = r.y;
        } else if r.y + r.h > at + view_h {
            at = r.y + r.h - view_h;
        }
    }
    at.clamp(0.0, max)
}

/// `frame` with only the focus targets that can be seen: the renderer lists a
/// focusable node even when a clip hides all of it (a control past the end of
/// a layer's box, a scrolled-off row), so Tab would stop on something
/// invisible and Enter would activate it. A visible target has a hit, since
/// hits are cut to the clip; the rest are dropped. Route a layer's input
/// through this.
pub fn reachable(mut frame: Frame) -> Frame {
    let seen = |id: &Id| frame.hits.iter().any(|h| h.id == *id);
    let keep: Vec<Id> = frame.focus.iter().copied().filter(seen).collect();
    frame.focus = keep;
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Act, Focus, Input, Key, Route};
    use rusty_render::{Frame, UiText, compose};

    const VIEW: (f32, f32) = (400.0, 300.0);

    fn at() -> Rect {
        Rect {
            x: 100.0,
            y: 50.0,
            w: 120.0,
            h: 80.0,
        }
    }

    fn btn(id: Id) -> Node {
        Node::row().width(50.0).height(28.0).id(id).focusable()
    }

    fn laid(root: Node) -> Frame {
        let font = UiText::embedded().expect("fonts");
        compose(
            &root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 300.0,
            },
            &font,
        )
    }

    fn content() -> Node {
        Node::column().child(btn(1)).child(btn(2))
    }

    #[test]
    fn a_click_inside_hits_the_content_and_outside_the_scrim() {
        let f = laid(layer(VIEW, at(), 9, 8, content()));
        let mut focus = Focus::default();
        let inside = f.route(&mut focus, Input::Click { x: 110.0, y: 60.0 });
        assert_eq!(inside.map(|m| (m.id, m.act)), Some((1, Act::Activate)));
        let outside = f.route(&mut focus, Input::Click { x: 5.0, y: 5.0 });
        assert_eq!(outside.map(|m| (m.id, m.act)), Some((9, Act::Activate)));
        assert_eq!(focus.owner(), None, "the scrim is not focusable");
    }

    #[test]
    fn a_click_on_a_blank_part_of_the_content_box_is_not_a_click_outside() {
        let f = laid(layer(VIEW, at(), 9, 8, content()));
        let mut focus = Focus::default();
        let blank = f.route(&mut focus, Input::Click { x: 200.0, y: 120.0 });
        assert_eq!(
            blank.map(|m| m.id),
            Some(8),
            "the content box, not the scrim"
        );
        assert_eq!(f.focus, vec![1, 2], "the content box is no tab stop");
        let edge = f.route(&mut focus, Input::Click { x: 99.0, y: 60.0 });
        assert_eq!(edge.map(|m| m.id), Some(9), "just outside the box");
    }

    #[test]
    fn controls_hidden_by_the_clip_are_not_reachable() {
        let tall = Node::column().child(btn(1)).child(btn(2));
        let small = Rect {
            x: 100.0,
            y: 50.0,
            w: 120.0,
            h: 28.0,
        };
        let raw = laid(layer(VIEW, small, 9, 8, tall));
        assert_eq!(raw.focus, vec![1, 2], "the renderer lists the hidden one");
        let f = reachable(raw);
        assert_eq!(f.focus, vec![1]);
        let mut focus = Focus::default();
        f.route(&mut focus, Input::Key(Key::Next));
        f.route(&mut focus, Input::Key(Key::Next));
        assert_eq!(focus.owner(), Some(1), "Tab never reaches the hidden one");
        focus.set(2);
        assert_eq!(f.route(&mut focus, Input::Key(Key::Activate)), None);
    }

    #[test]
    fn tab_wraps_inside_the_layer_and_never_reaches_the_view() {
        let view = laid(Node::column().child(btn(50)).child(btn(51)));
        let f = laid(layer(VIEW, at(), 9, 8, content()));
        assert_eq!(f.focus, vec![1, 2], "only the content is a tab stop");
        let mut focus = Focus::default();
        focus.next(&view);
        let before = focus; // the view's focus, kept to restore on close
        let mut seen = vec![];
        for _ in 0..3 {
            f.route(&mut focus, Input::Key(Key::Next));
            seen.push(focus.owner());
        }
        assert_eq!(seen, [Some(1), Some(2), Some(1)]);
        f.route(&mut focus, Input::Key(Key::Prev));
        assert_eq!(focus.owner(), Some(2), "shift-tab wraps too");
        assert_eq!(before.owner(), Some(50), "the view's own focus is kept");
        let msg = f.route(&mut focus, Input::Key(Key::Activate));
        assert_eq!(msg.map(|m| m.id), Some(2));
    }

    #[test]
    fn content_larger_than_its_box_is_clipped_and_cannot_cover_the_scrim() {
        let wide = Node::row().width(900.0).height(500.0).id(1).focusable();
        let f = laid(layer(VIEW, at(), 9, 8, wide));
        let hit = f.hits.iter().find(|h| h.id == 1).expect("content").rect;
        assert!(hit.x >= 100.0 - 0.01 && hit.x + hit.w <= 220.01, "{hit:?}");
        assert!(hit.y >= 50.0 - 0.01 && hit.y + hit.h <= 130.01, "{hit:?}");
        assert_eq!(f.hit_test(300.0, 200.0), Some(9));
    }

    #[test]
    fn a_box_with_no_area_or_bad_numbers_drops_the_content_and_its_tab_stops() {
        let nan = f32::NAN;
        for rect in [
            Rect {
                x: 10.0,
                y: 10.0,
                w: 0.0,
                h: 50.0,
            },
            Rect {
                x: 10.0,
                y: 10.0,
                w: 50.0,
                h: -4.0,
            },
            Rect {
                x: 500.0,
                y: 10.0,
                w: 50.0,
                h: 50.0,
            },
            Rect {
                x: nan,
                y: 10.0,
                w: 50.0,
                h: 50.0,
            },
            Rect {
                x: 10.0,
                y: 10.0,
                w: f32::INFINITY,
                h: nan,
            },
        ] {
            let f = laid(layer(VIEW, rect, 9, 8, content()));
            assert!(f.focus.is_empty(), "{rect:?}");
            assert_eq!(f.hit_test(5.0, 5.0), Some(9), "{rect:?}: the scrim stays");
        }
    }

    #[test]
    fn a_box_hanging_over_the_edge_is_held_inside_the_bounds() {
        let rect = Rect {
            x: 350.0,
            y: 250.0,
            w: 120.0,
            h: 80.0,
        };
        let f = laid(layer(VIEW, rect, 9, 8, content()));
        for h in f.hits.iter().filter(|h| h.id != 9) {
            assert!(
                h.rect.x + h.rect.w <= 400.01 && h.rect.y + h.rect.h <= 300.01,
                "{h:?}"
            );
        }
    }

    #[test]
    fn unusable_bounds_give_an_empty_box_with_no_targets() {
        for bounds in [
            (0.0, 300.0),
            (400.0, -1.0),
            (f32::NAN, 300.0),
            (f32::INFINITY, f32::INFINITY),
        ] {
            let f = laid(layer(bounds, at(), 9, 8, content()));
            assert!(f.hits.is_empty() && f.focus.is_empty(), "{bounds:?}");
        }
    }

    fn short() -> Rect {
        Rect {
            x: 100.0,
            y: 50.0,
            w: 120.0,
            h: 56.0,
        }
    }

    fn three() -> Node {
        Node::column().child(btn(1)).child(btn(2)).child(btn(3))
    }

    #[test]
    fn a_wheel_turn_over_a_short_layer_scrolls_and_the_offset_moves_the_content() {
        let f = laid(layer_scroll(VIEW, short(), 9, (8, 0.0), three()));
        let mut focus = Focus::default();
        let turn = Input::Scroll {
            x: 110.0,
            y: 60.0,
            dy: 28.0,
        };
        assert_eq!(f.route(&mut focus, turn).map(|m| m.id), Some(8));
        let f = laid(layer_scroll(VIEW, short(), 9, (8, 28.0), three()));
        let ids: Vec<Id> = f.hits.iter().map(|h| h.id).collect();
        assert!(
            !ids.contains(&1) && ids.contains(&2) && ids.contains(&3),
            "{ids:?}"
        );
    }

    #[test]
    fn tab_reaches_every_control_and_settle_scrolls_it_into_view() {
        let font = UiText::embedded().expect("fonts");
        let mut offset = 0.0;
        let mut focus = Focus::default();
        let mut seen = vec![];
        for _ in 0..4 {
            let f = laid(layer_scroll(VIEW, short(), 9, (8, offset), three()));
            f.route(&mut focus, Input::Key(Key::Next));
            offset = settle(&three(), &font, 120.0, 56.0, offset, focus.owner());
            let f = laid(layer_scroll(VIEW, short(), 9, (8, offset), three()));
            let id = focus.owner().expect("focus");
            assert!(
                f.hits.iter().any(|h| h.id == id),
                "{id} is shown at {offset}"
            );
            assert_eq!(
                f.route(&mut focus, Input::Key(Key::Activate)).map(|m| m.id),
                Some(id)
            );
            seen.push(id);
        }
        assert_eq!(seen, [1, 2, 3, 1], "wraps back to the top");
        assert_eq!(offset, 0.0);
    }

    #[test]
    fn settle_clamps_the_offset_and_moves_the_least() {
        let font = UiText::embedded().expect("fonts");
        let at = |offset, focus| settle(&three(), &font, 120.0, 56.0, offset, focus);
        assert_eq!(at(0.0, None), 0.0);
        assert_eq!(at(500.0, None), 28.0, "84 px of content in 56");
        assert_eq!(at(-5.0, None), 0.0);
        assert_eq!(at(f32::NAN, None), 0.0);
        assert_eq!(at(0.0, Some(3)), 28.0);
        assert_eq!(at(28.0, Some(1)), 0.0);
        assert_eq!(at(0.0, Some(2)), 0.0, "already shown");
        assert_eq!(at(0.0, Some(99)), 0.0, "not in the content");
    }

    #[test]
    fn a_dialog_taller_than_its_layer_keeps_every_button_reachable() {
        use crate::{Skin, dialog};
        use rusty_render::{Chrome, Theme};
        let font = UiText::embedded().expect("fonts");
        let chrome = Chrome::from_theme(&Theme::default());
        let skin = Skin::new(&chrome, 1.0);
        let body = ["a"; 12];
        let d = dialog(skin, &font, 1, "Title", &body, &["No", "Yes"], 1);
        let rect = Rect {
            x: 20.0,
            y: 20.0,
            w: 380.0,
            h: 120.0,
        };
        let offset = settle(&d, &font, 380.0, 120.0, 1e9, Some(2));
        assert!(offset > 0.0);
        let f = laid(layer_scroll(VIEW, rect, 9, (8, offset), d));
        assert!(f.hits.iter().any(|h| h.id == 2), "the last button is shown");
        assert!(
            f.hits
                .iter()
                .filter(|h| h.id != 9)
                .all(|h| h.rect.y + h.rect.h <= 140.01)
        );
    }

    #[test]
    fn a_scrolling_modal_is_tabbed_both_ways_and_a_plain_layer_still_skips_clipped_controls() {
        let font = UiText::embedded().expect("fonts");
        let view = laid(Node::column().child(btn(50)));
        let plain = reachable(laid(layer(VIEW, short(), 9, 8, three())));
        assert_eq!(plain.focus, vec![1, 2], "the clipped last one is skipped");
        let mut focus = Focus::default();
        focus.next(&view);
        let mut offset = 0.0;
        let raw = laid(layer_scroll(VIEW, short(), 9, (8, offset), three()));
        assert_eq!(raw.focus, vec![1, 2, 3], "the background is not a tab stop");
        raw.route(&mut focus, Input::Key(Key::Prev));
        assert_eq!(
            focus.owner(),
            Some(3),
            "shift-tab from the top wraps to the last"
        );
        offset = settle(&three(), &font, 120.0, 56.0, offset, focus.owner());
        let shown = laid(layer_scroll(VIEW, short(), 9, (8, offset), three()));
        let msg = shown.route(&mut focus, Input::Key(Key::Activate));
        assert_eq!(
            msg.map(|m| m.id),
            Some(3),
            "revealed before it is activated"
        );
    }

    #[test]
    fn settle_measures_a_growing_root_as_the_scroll_box_lays_it_out() {
        let font = UiText::embedded().expect("fonts");
        let grow = || {
            Node::column()
                .grow(1.0)
                .child(Node::row().grow(1.0))
                .child(btn(5))
        };
        assert_eq!(settle(&grow(), &font, 120.0, 56.0, 0.0, Some(5)), 0.0);
        let f = laid(layer_scroll(VIEW, short(), 9, (8, 0.0), grow()));
        assert!(f.hits.iter().any(|h| h.id == 5), "the button is shown");
    }

    #[test]
    fn settle_reaches_a_control_after_a_million_pixels_of_content() {
        let font = UiText::embedded().expect("fonts");
        let tall = || {
            Node::column()
                .child(Node::row().height(1.2e6))
                .child(btn(5))
        };
        let at = settle(&tall(), &font, 120.0, 56.0, 0.0, Some(5));
        assert_eq!(at, 1.2e6 + 28.0 - 56.0);
    }
}
