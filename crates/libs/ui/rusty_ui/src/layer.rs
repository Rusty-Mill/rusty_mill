//! An overlay layer (card #1865): content floating over a view, with a
//! click-catching scrim behind it. The layer is its own tree: the caller
//! composes it separately from the view and routes input to it alone while
//! it is open, which is the focus trap: Tab and Shift-Tab wrap inside the
//! layer's own targets and nothing of the view behind can be reached or
//! activated. Pure node building; the caller keeps whether a layer is open.

use rusty_render::{Frame, Id, Node, Rect};

/// A layer `bounds` px big (the view's size): `content` in the box `at`
/// (where [`place`](crate::place) put it, in the same px; held inside
/// `bounds`, content larger than it is clipped, painting and hits), over a
/// scrim that fills `bounds` and is one hit target `scrim_id` (not focusable):
/// a click outside the content lands on it, which is the caller's cue to
/// close the layer. The content box is itself one hit target `panel_id`
/// (not focusable, under the content's own targets): a click on its blank
/// parts, a dialog's padding or a menu's rule, lands on it, not on the scrim,
/// and the caller ignores it. The scrim paints nothing, so the view shows through (a
/// popover or menu); dimming a modal needs a translucent fill, which the
/// renderer's `0xRRGGBB` quads do not have, and follows with it. Content in a
/// box with no area is dropped, so a hidden control is not in the tab order.
/// Bounds that are not finite are an empty box.
///
/// Content taller or wider than its box is clipped, but the renderer still lists
/// its hidden controls as focus targets: pass the composed layer through
/// [`reachable`] before routing input to it.
///
/// To close it restore the focus the view had before: `Focus` is `Copy`, so
/// keep a copy when opening.
///
/// Call sites: the select menu under its trigger and the dialog centred over
/// the view.
pub fn layer(bounds: (f32, f32), at: Rect, scrim_id: Id, panel_id: Id, content: Node) -> Node {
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
    let clip = Node::column()
        .scroll(0.0)
        .inset(x, y, bw - x - w, bh - y - h);
    outer.child(
        clip.child(
            Node::stack()
                .width(w)
                .height(h)
                .child(Node::row().id(panel_id))
                .child(content),
        ),
    )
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
        assert_eq!(blank.map(|m| m.id), Some(8), "the panel, not the scrim");
        assert_eq!(f.focus, vec![1, 2], "the panel is no tab stop");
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
}
