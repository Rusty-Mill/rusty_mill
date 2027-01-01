//! The one focus owner of a view: which target has the keyboard.

use crate::Skin;
use rusty_render::{Frame, Id, Item, Rect};

const RING_W: f32 = 2.0;
const RING_RADIUS: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Forward,
    Back,
}

/// At most one focused target. It survives re-layout; if its target leaves the
/// tree, the next move starts again from the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus(Option<Id>);

impl Focus {
    pub fn owner(self) -> Option<Id> {
        self.0
    }

    pub fn set(&mut self, id: Id) {
        self.0 = Some(id);
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// `frame` with a ring drawn over the focused target's visible box, in the
    /// text colour so it shows on every fill, the accent included. The same
    /// for every kit widget: the ring follows the target, not the builder. No
    /// owner, or one that is not visible in `frame`, draws none.
    pub fn ring(self, mut frame: Frame, skin: Skin) -> Frame {
        let Some(hit) = self
            .0
            .and_then(|id| frame.hits.iter().rev().find(|h| h.id == id))
        else {
            return frame;
        };
        let s = skin.scale;
        let rect = hit.rect;
        frame.scene.items.push(Item::Clip(None));
        // Two tones: a `text` ring, and a `base` line just inside it, so the
        // ring shows on a fill the same colour as `text` (an accent that a
        // theme sets equal to it) as well as on one of the same colour as `base`.
        let w = RING_W * s;
        let ring = |rect, radius, width, color| Item::Border {
            rect,
            radius,
            width,
            color,
        };
        let (text, base) = (skin.chrome.text, skin.chrome.base);
        frame.scene.items.push(ring(rect, RING_RADIUS * s, w, text));
        if rect.w > 2.0 * w && rect.h > 2.0 * w {
            let inner = Rect {
                x: rect.x + w,
                y: rect.y + w,
                w: rect.w - 2.0 * w,
                h: rect.h - 2.0 * w,
            };
            let radius = (RING_RADIUS - RING_W).max(0.0) * s;
            frame.scene.items.push(ring(inner, radius, s, base));
        } else {
            // Too small for the inset: the far half of the box's longer side
            // is `base` over the `text` half, so on a fill of either colour
            // one half still shows (a single pixel cannot show both).
            let far = if rect.w >= rect.h {
                Rect {
                    x: rect.x + rect.w / 2.0,
                    w: rect.w / 2.0,
                    ..rect
                }
            } else {
                Rect {
                    y: rect.y + rect.h / 2.0,
                    h: rect.h / 2.0,
                    ..rect
                }
            };
            frame.scene.items.push(Item::Quad {
                rect: far,
                radius: 0.0,
                color: base,
            });
        }
        frame
    }

    /// Move to the next focusable target of `frame`, wrapping.
    pub fn next(&mut self, frame: &Frame) {
        self.step(frame, Way::Forward);
    }

    /// Move to the previous focusable target of `frame`, wrapping.
    pub fn prev(&mut self, frame: &Frame) {
        self.step(frame, Way::Back);
    }

    fn step(&mut self, frame: &Frame, way: Way) {
        let n = frame.focus.len();
        let at = self
            .0
            .and_then(|id| frame.focus.iter().position(|&f| f == id));
        self.0 = match (n, at) {
            (0, _) => None,
            (_, None) => frame
                .focus
                .get(if way == Way::Forward { 0 } else { n - 1 })
                .copied(),
            (_, Some(i)) => {
                Some(frame.focus[(i + if way == Way::Forward { 1 } else { n - 1 }) % n])
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Node, UiText, compose};

    fn frame(ids: &[Id]) -> Frame {
        let tree = Node::column().children(
            ids.iter()
                .map(|&i| Node::row().height(5.0).id(i).focusable())
                .chain([Node::row().id(99)]),
        );
        compose(
            &tree,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 100.0,
            },
            &UiText::embedded().expect("fonts"),
        )
    }

    #[test]
    fn next_and_prev_walk_the_tab_order_and_wrap() {
        let f = frame(&[4, 7, 9]);
        let mut focus = Focus::default();
        let walk: Vec<_> = (0..4)
            .map(|_| {
                focus.next(&f);
                focus.owner()
            })
            .collect();
        assert_eq!(walk, [Some(4), Some(7), Some(9), Some(4)]);
        focus.prev(&f);
        assert_eq!(focus.owner(), Some(9));
    }

    #[test]
    fn prev_from_nothing_starts_at_the_last() {
        let mut focus = Focus::default();
        focus.prev(&frame(&[4, 7, 9]));
        assert_eq!(focus.owner(), Some(9));
    }

    #[test]
    fn prev_from_nothing_starts_at_the_last_of_two() {
        let mut focus = Focus::default();
        focus.prev(&frame(&[4, 7]));
        assert_eq!(focus.owner(), Some(7));
    }

    #[test]
    fn a_target_that_left_the_tree_restarts_the_walk() {
        let mut focus = Focus::default();
        focus.set(7);
        focus.next(&frame(&[4, 9]));
        assert_eq!(focus.owner(), Some(4));
    }

    #[test]
    fn nothing_focusable_means_no_owner() {
        let mut focus = Focus::default();
        focus.set(1);
        focus.next(&frame(&[]));
        assert_eq!(focus.owner(), None);
    }

    #[test]
    fn the_ring_marks_the_focused_target_of_every_kit_widget() {
        use crate::{Entry, Row, Skin, button, checkbox, dialog, menu, select, tabs, tree};
        use rusty_render::{Chrome, Theme};
        let (c, font) = (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        );
        let skin = Skin::new(&c, 1.0);
        let rows = [
            Row {
                label: "a",
                depth: 0,
                open: Some(true),
            },
            Row {
                label: "b",
                depth: 1,
                open: None,
            },
        ];
        let entries = [Entry::item("Open"), Entry::item("Save")];
        let widgets = [
            ("checkbox", checkbox(skin, &font, 1, "Mute", false)),
            ("tabs", tabs(skin, &font, 1, &["A", "B"], 0)),
            ("button", button(skin, &font, 1, "OK", true)),
            (
                "dialog",
                dialog(skin, &font, 1, "T", &["body"], &["No", "Yes"], 1),
            ),
            ("menu", menu(skin, &font, 1, &entries, None)),
            ("select", select(skin, &font, 1, 120.0, "Dark", false)),
            ("tree", tree(skin, 1, &rows, Some(0))),
        ];
        for (name, node) in widgets {
            let whole = Rect {
                x: 0.0,
                y: 0.0,
                w: 500.0,
                h: 300.0,
            };
            let frame = compose(&node, whole, &font);
            assert!(!frame.focus.is_empty(), "{name} has targets");
            for &id in &frame.focus {
                let mut focus = Focus::default();
                focus.set(id);
                let ringed = focus.ring(frame.clone(), skin);
                let rect = frame
                    .hits
                    .iter()
                    .rev()
                    .find(|h| h.id == id)
                    .expect("hit")
                    .rect;
                assert_eq!(
                    ringed.scene.items.len(),
                    frame.scene.items.len() + 3,
                    "{name} {id}"
                );
                assert!(
                    matches!(&ringed.scene.items[frame.scene.items.len() + 1], Item::Border { rect: r, color, .. } if *r == rect && *color == c.text),
                    "{name} {id}: a ring on its box"
                );
            }
        }
    }

    #[test]
    fn no_owner_or_an_unseen_owner_draws_no_ring() {
        use rusty_render::{Chrome, Theme};
        let c = Chrome::from_theme(&Theme::default());
        let skin = Skin::new(&c, 1.0);
        let f = frame(&[4]);
        assert_eq!(Focus::default().ring(f.clone(), skin), f);
        let mut gone = Focus::default();
        gone.set(50);
        assert_eq!(gone.ring(f.clone(), skin), f);
    }

    #[test]
    fn the_ring_shows_on_a_fill_the_colour_of_the_text() {
        use crate::{Row, tree};
        use rusty_render::{Chrome, Pixmap, Theme};
        let mut c = Chrome::from_theme(&Theme::default());
        c.accent = c.text; // a theme whose accent equals its text colour
        let skin = Skin::new(&c, 1.0);
        let font = UiText::embedded().expect("fonts");
        let rows = [Row {
            label: "a",
            depth: 0,
            open: None,
        }];
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 120.0,
            h: 24.0,
        };
        let frame = compose(&tree(skin, 1, &rows, Some(0)), whole, &font);
        let paint = |f: &Frame| {
            let mut px = Pixmap::new(120, 24, 0x000000);
            f.scene
                .paint(&mut px, &mut UiText::embedded().expect("fonts"));
            px.pixels()
                .iter()
                .map(|p| p & 0xFF_FFFF)
                .collect::<Vec<_>>()
        };
        let mut focus = Focus::default();
        focus.set(1);
        let (plain, ringed) = (paint(&frame), paint(&focus.ring(frame.clone(), skin)));
        let base = c.base & 0xFF_FFFF;
        let count = |v: &[u32]| v.iter().filter(|&&p| p == base).count();
        assert!(
            count(&ringed) > count(&plain),
            "the ring is visible on the accent row"
        );
    }

    #[test]
    fn the_ring_shows_on_a_text_or_base_coloured_target_clipped_to_a_sliver() {
        use crate::{Row, tree};
        use rusty_render::{Chrome, Pixmap, Theme};
        let mut c = Chrome::from_theme(&Theme::default());
        for (h, fill) in [1.0, 2.0, 4.0]
            .into_iter()
            .flat_map(|h| [(h, c.text), (h, c.base)])
        {
            c.accent = fill;
            let skin = Skin::new(&c, 1.0);
            let font = UiText::embedded().expect("fonts");
            let rows = [Row {
                label: "",
                depth: 0,
                open: None,
            }];
            // A selected row scrolled up by 10px inside an `h`-px viewport.
            let view = Node::column()
                .height(h)
                .scroll(10.0)
                .child(tree(skin, 1, &rows, Some(0)));
            let whole = Rect {
                x: 0.0,
                y: 0.0,
                w: 60.0,
                h,
            };
            let frame = compose(&view, whole, &font);
            assert_eq!(frame.hits.len(), 1, "h={h}");
            let paint = |f: &Frame| {
                let mut px = Pixmap::new(60, h as usize, 0x000000);
                f.scene
                    .paint(&mut px, &mut UiText::embedded().expect("fonts"));
                px.pixels().to_vec()
            };
            let mut focus = Focus::default();
            focus.set(1);
            assert_ne!(
                paint(&focus.ring(frame.clone(), skin)),
                paint(&frame),
                "h={h}, fill={fill:06x}"
            );
        }
    }
}
