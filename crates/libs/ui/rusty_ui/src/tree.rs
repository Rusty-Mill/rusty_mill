//! A tree as a node builder (card #1865): flat rows with a depth, so the
//! caller keeps the open set and passes only the visible rows.

use crate::Skin;
use rusty_render::{Id, Node, Role, Weight};

const ROW_H: f32 = 24.0;
const INDENT: f32 = 16.0;
const SLOT: f32 = 14.0;
const MARK: f32 = 8.0;
const BAR: f32 = 2.0;
const LABEL_PX: f32 = 13.0;
const GAP: f32 = 4.0;
const PAD: f32 = 6.0;

/// One visible row of a [`tree`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row<'a> {
    pub label: &'a str,
    /// Levels below the root rows (0).
    pub depth: u16,
    /// `Some(open)` for a row with children, `None` for a leaf.
    pub open: Option<bool>,
}

/// A tree: row `i` is a hit and focus target `first + i` (none when that
/// overflows `Id`). Branches carry a minus (open) or plus (closed) box; a
/// leaf keeps the slot empty so labels line up. The `selected` row is the
/// accent with `on_accent` text. Rows fill their parent's width.
pub fn tree(skin: Skin, first: Id, rows: &[Row], selected: Option<usize>) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let line = |i: usize, r: &Row| {
        let on = selected == Some(i);
        let ink = if on { c.on_accent } else { c.text };
        let mark = match r.open {
            None => Node::row().width(SLOT * s),
            Some(open) => {
                let bar = |w: f32, h: f32| {
                    Node::row()
                        .fill(if on { c.on_accent } else { c.muted }, 0.0)
                        .inset(
                            (SLOT - w) / 2.0 * s,
                            (ROW_H - h) / 2.0 * s,
                            (SLOT - w) / 2.0 * s,
                            (ROW_H - h) / 2.0 * s,
                        )
                };
                let plus = (!open).then(|| bar(BAR, MARK));
                Node::stack()
                    .width(SLOT * s)
                    .height(ROW_H * s)
                    .child(bar(MARK, BAR))
                    .children(plus)
            }
        };
        // Side spacers, not `pad`, which would also squeeze the row's height.
        let side = || Node::row().width(PAD * s);
        let mut row = Node::row()
            .height(ROW_H * s)
            .gap(GAP * s)
            .child(side())
            .child(Node::row().width(f32::from(r.depth) * INDENT * s))
            .child(mark)
            .child(Node::text(r.label, Weight::Regular, LABEL_PX * s, ink))
            .child(side());
        if on {
            row = row.fill(c.accent, 4.0 * s);
        }
        match Id::try_from(i).ok().and_then(|i| first.checked_add(i)) {
            Some(id) => {
                let row = row
                    .id(id)
                    .focusable()
                    .role(Role::TreeItem, r.label)
                    .selected(on);
                match r.open {
                    Some(o) => row.expanded(o),
                    None => row,
                }
            }
            None => row,
        }
    };
    Node::column().children(rows.iter().enumerate().map(|(i, r)| line(i, r)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, UiText, compose};

    fn laid(root: &Node, font: &UiText) -> Frame {
        compose(
            root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 300.0,
                h: 200.0,
            },
            font,
        )
    }

    const ROWS: [Row; 3] = [
        Row {
            label: "src",
            depth: 0,
            open: Some(true),
        },
        Row {
            label: "main.rs",
            depth: 1,
            open: None,
        },
        Row {
            label: "docs",
            depth: 0,
            open: Some(false),
        },
    ];

    #[test]
    fn rows_are_numbered_from_the_first_id_and_stack_top_down() {
        let (c, font) = (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        );
        let f = laid(&tree(Skin::new(&c, 1.0), 7, &ROWS, None), &font);
        assert_eq!(f.focus, vec![7, 8, 9]);
        let y = |id| {
            f.hits
                .iter()
                .find(|h| h.id == id)
                .map(|h| h.rect.y)
                .expect("row")
        };
        assert!(y(7) < y(8) && y(8) < y(9));
    }

    #[test]
    fn selection_open_state_and_depth_change_the_paint_not_the_targets() {
        let (c, font) = (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        );
        let skin = Skin::new(&c, 1.0);
        let base = laid(&tree(skin, 1, &ROWS, None), &font);
        let sel = laid(&tree(skin, 1, &ROWS, Some(1)), &font);
        assert_ne!(base.scene, sel.scene);
        assert_eq!(base.hits, sel.hits);
        let mut shut = ROWS;
        shut[0].open = Some(false);
        assert_ne!(
            base.scene,
            laid(&tree(skin, 1, &shut, None), &font).scene,
            "plus vs minus"
        );
        let mut deep = ROWS;
        deep[1].depth = 3;
        assert_ne!(
            base.scene,
            laid(&tree(skin, 1, &deep, None), &font).scene,
            "indent"
        );
    }

    #[test]
    fn label_and_branch_mark_are_centred_in_the_row_at_both_scales() {
        let (c, font) = (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        );
        for s in [1.0, 2.0] {
            let rows = [Row {
                label: "src",
                depth: 0,
                open: Some(false),
            }];
            let f = laid(&tree(Skin::new(&c, s), 1, &rows, None), &font);
            let row = f.hits[0].rect;
            assert_eq!(row.h, ROW_H * s, "padding does not shrink the row");
            let mid = row.y + row.h / 2.0;
            for item in &f.scene.items {
                match item {
                    Item::Text(t) => {
                        let want = mid + font.centre_drop(LABEL_PX * s);
                        assert!((t.baseline - want).abs() < 0.01, "label at {s}x");
                    }
                    Item::Quad { rect, .. } => {
                        assert!((rect.y + rect.h / 2.0 - mid).abs() < 0.5, "mark at {s}x");
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn overflowing_row_ids_get_no_target() {
        let (c, font) = (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        );
        let f = laid(&tree(Skin::new(&c, 1.0), Id::MAX, &ROWS, None), &font);
        assert_eq!(f.focus, vec![Id::MAX]);
    }
}
