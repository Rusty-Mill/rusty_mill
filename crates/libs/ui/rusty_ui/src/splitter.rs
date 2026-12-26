//! A splitter as a node builder (card #1865): two panes and a draggable
//! handle between them. Stateless: the caller keeps the handle position and
//! moves it from the pointer, clamping with [`split_pos`].

use crate::Skin;
use rusty_render::{Id, Node};

/// The handle's grab width in logical px; the line inside it is one px.
const HANDLE: f32 = 6.0;

/// Which way the panes sit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Side by side: the handle is a vertical line and `pos` is a width.
    Across,
    /// One above the other: the handle is a horizontal line and `pos` is a height.
    Down,
}

/// The handle thickness in device px at `scale`: what a drag has to leave
/// out of `total` and what [`split_pos`] reserves.
pub fn handle_px(scale: f32) -> f32 {
    HANDLE * scale
}

/// Where the first pane ends, in device px: `want` kept at least `min_a` from
/// the start and `min_b` from the end of `total`, after a handle `handle`
/// thick. When both minimums cannot fit, the panes share what is left
/// equally; a NaN `want` or any non-finite size counts as 0. Never leaves
/// `0..=total - handle`.
pub fn split_pos(want: f32, total: f32, handle: f32, min_a: f32, min_b: f32) -> f32 {
    let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (total, handle) = (clean(total), clean(handle));
    let room = (total - handle).max(0.0);
    let (lo, hi) = (clean(min_a), room - clean(min_b));
    if hi < lo {
        return room / 2.0;
    }
    clean(want).clamp(lo, hi)
}

/// The geometry of a [`split`], in device px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    pub axis: Axis,
    /// The box's length along `axis`.
    pub total: f32,
    /// The box's size the other way: the panes and the handle fill it.
    pub cross: f32,
    /// Where the first pane ends, as [`split_pos`] leaves it; held inside the
    /// box if it is not.
    pub pos: f32,
    /// The handle is being dragged: its line is the accent.
    pub active: bool,
}

/// Two panes `a` and `b` in a `total` by `cross` box (device px, as for
/// [`blocks`](crate::blocks)) with the handle between them one target, `id`,
/// `HANDLE` logical px thick, its line in the accent while `active` and in
/// the edge colour otherwise. A `total` under the handle's thickness, or
/// not finite, gives an empty untargeted box.
///
/// Call sites: the sidebar beside the editor ([`Axis::Across`]) and the
/// terminal panel under it ([`Axis::Down`]).
pub fn split(skin: Skin, id: Id, geometry: Split, a: Node, b: Node) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let Split {
        axis,
        total,
        cross,
        pos,
        active,
    } = geometry;
    let clean = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (total, cross) = (clean(total), clean(cross));
    let sized = |n: Node, len: f32| match axis {
        Axis::Across => n.width(len).height(cross),
        Axis::Down => n.height(len).width(cross),
    };
    let outer = sized(
        match axis {
            Axis::Across => Node::row(),
            Axis::Down => Node::column(),
        },
        total,
    );
    let h = handle_px(s);
    if total < h {
        return outer;
    }
    let pos = split_pos(pos, total, h, 0.0, 0.0);
    let ink = if active { c.accent } else { c.line };
    let l = (h - s) / 2.0;
    let rule = match axis {
        Axis::Across => Node::row().fill(ink, 0.0).inset(l, 0.0, l, 0.0),
        Axis::Down => Node::row().fill(ink, 0.0).inset(0.0, l, 0.0, l),
    };
    let handle = sized(Node::stack(), h).child(rule).id(id).focusable();
    outer
        .child(sized(Node::stack(), pos).child(a))
        .child(handle)
        .child(sized(Node::stack(), total - pos - h).child(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Focus, Input, Key, Route};
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, UiText, compose};

    fn setup() -> (Chrome, UiText) {
        (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        )
    }

    fn laid(node: &Node, font: &UiText) -> Frame {
        compose(
            &Node::column().child(node.clone()),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 300.0,
            },
            font,
        )
    }

    fn pane(id: Id) -> Node {
        Node::row().id(id).focusable()
    }

    fn rect(f: &Frame, id: Id) -> Rect {
        f.hits.iter().find(|h| h.id == id).expect("target").rect
    }

    #[test]
    fn the_position_stays_off_the_minimums_and_inside_the_box() {
        // 200 box, 6 handle: the first pane may end in 40..=134.
        assert_eq!(split_pos(100.0, 200.0, 6.0, 40.0, 60.0), 100.0);
        assert_eq!(split_pos(10.0, 200.0, 6.0, 40.0, 60.0), 40.0);
        assert_eq!(split_pos(190.0, 200.0, 6.0, 40.0, 60.0), 134.0);
        assert_eq!(split_pos(f32::NAN, 200.0, 6.0, 40.0, 60.0), 40.0);
        assert_eq!(split_pos(f32::INFINITY, 200.0, 6.0, 40.0, 60.0), 40.0);
        // Minimums that cannot both fit share what is left.
        assert_eq!(split_pos(0.0, 100.0, 6.0, 80.0, 80.0), 47.0);
        // Nothing to split.
        assert_eq!(split_pos(5.0, 4.0, 6.0, 0.0, 0.0), 0.0);
        assert_eq!(split_pos(5.0, f32::NAN, 6.0, 0.0, 0.0), 0.0);
        assert_eq!(split_pos(-5.0, 200.0, 6.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn across_puts_the_handle_at_pos_and_the_second_pane_after_it() {
        let (c, font) = setup();
        for s in [1.0, 2.0] {
            let skin = Skin::new(&c, s);
            let (total, pos) = (300.0 * s, 100.0 * s);
            let f = laid(
                &split(
                    skin,
                    5,
                    Split {
                        axis: Axis::Across,
                        total,
                        cross: 300.0,
                        pos,
                        active: false,
                    },
                    pane(1),
                    pane(2),
                ),
                &font,
            );
            let (a, h, b) = (rect(&f, 1), rect(&f, 5), rect(&f, 2));
            assert!((a.x).abs() < 0.01 && (a.w - pos).abs() < 0.01, "{a:?}");
            assert!(
                (h.x - pos).abs() < 0.01 && (h.w - handle_px(s)).abs() < 0.01,
                "{h:?}"
            );
            assert!((b.x - pos - handle_px(s)).abs() < 0.01, "{b:?}");
            assert!(
                (b.x + b.w - total).abs() < 0.01,
                "ends at the box end: {b:?}"
            );
            assert_eq!(f.focus.len(), 3);
        }
    }

    #[test]
    fn down_stacks_the_panes_with_a_horizontal_handle() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let f = laid(
            &split(
                skin,
                5,
                Split {
                    axis: Axis::Down,
                    total: 200.0,
                    cross: 300.0,
                    pos: 80.0,
                    active: false,
                },
                pane(1),
                pane(2),
            ),
            &font,
        );
        let (a, h, b) = (rect(&f, 1), rect(&f, 5), rect(&f, 2));
        assert!((a.h - 80.0).abs() < 0.01 && a.y.abs() < 0.01, "{a:?}");
        assert!(
            (h.y - 80.0).abs() < 0.01 && (h.h - HANDLE).abs() < 0.01,
            "{h:?}"
        );
        assert!(
            (b.y - 80.0 - HANDLE).abs() < 0.01 && (b.y + b.h - 200.0).abs() < 0.01,
            "{b:?}"
        );
    }

    #[test]
    fn a_dragged_handle_is_the_accent_line_and_a_resting_one_the_edge() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let line = |active| {
            let f = laid(
                &split(
                    skin,
                    5,
                    Split {
                        axis: Axis::Across,
                        total: 200.0,
                        cross: 300.0,
                        pos: 80.0,
                        active,
                    },
                    pane(1),
                    pane(2),
                ),
                &font,
            );
            f.scene.items.iter().find_map(|i| match i {
                Item::Quad { rect, color, .. } if rect.w == 1.0 => Some(*color),
                _ => None,
            })
        };
        assert_eq!(line(true), Some(c.accent));
        assert_eq!(line(false), Some(c.line));
    }

    #[test]
    fn a_box_under_the_handle_is_no_target_so_tab_and_activate_skip_it() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        for total in [5.0, 0.0, -3.0, f32::NAN, f32::INFINITY] {
            let root = Node::column().child(
                Node::row()
                    .child(split(
                        skin,
                        5,
                        Split {
                            axis: Axis::Across,
                            total,
                            cross: 300.0,
                            pos: 0.0,
                            active: false,
                        },
                        Node::row(),
                        Node::row(),
                    ))
                    .child(pane(9)),
            );
            let f = laid(&root, &font);
            assert_eq!(f.focus, vec![9], "{total}");
            let mut focus = Focus::default();
            f.route(&mut focus, Input::Key(Key::Next));
            assert_eq!(focus.owner(), Some(9), "{total}");
        }
    }

    #[test]
    fn a_position_past_the_box_is_held_inside_it_and_panes_fill_the_other_way() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        for pos in [500.0, -40.0, f32::NAN] {
            let f = laid(
                &split(
                    skin,
                    5,
                    Split {
                        axis: Axis::Across,
                        total: 200.0,
                        cross: 300.0,
                        pos,
                        active: false,
                    },
                    pane(1),
                    pane(2),
                ),
                &font,
            );
            let (a, h, b) = (rect(&f, 1), rect(&f, 5), rect(&f, 2));
            assert!(a.w >= -0.01 && b.w >= -0.01, "{pos}: {a:?} {b:?}");
            assert!(
                b.x + b.w <= 200.01 && h.x + h.w <= 200.01,
                "{pos}: {h:?} {b:?}"
            );
            assert!(
                (a.h - 300.0).abs() < 0.01 && (b.h - 300.0).abs() < 0.01,
                "full height"
            );
        }
    }
}
