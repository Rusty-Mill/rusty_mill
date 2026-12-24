//! The widget kit as node builders (card #1865): each builder returns a
//! [`Node`] tree for a controller to place, with the ids it was given as hit
//! and focus targets. No retained widget objects: the caller keeps the state
//! (which tab, whether checked) and rebuilds the tree.

use crate::Skin;
use rusty_render::{Id, Node, UiText, Weight};

const CONTROL_H: f32 = 28.0;
const LABEL_PX: f32 = 13.0;
const BOX: f32 = 16.0;
const BOX_RADIUS: f32 = 4.0;
const MARK: f32 = 8.0;
const GAP: f32 = 8.0;
const TAB_PAD: f32 = 12.0;
const TAB_RADIUS: f32 = 6.0;
const UNDERLINE: f32 = 2.0;

/// A checkbox with its `label`: one hit and focus target, `id`, over the box
/// and the label, as wide as they are (measured with `font`). Checked, the box is the accent with a mark in `on_accent`;
/// unchecked, it is an empty box on `raised` with the `line` edge.
pub fn checkbox(skin: Skin, font: &UiText, id: Id, label: &str, checked: bool) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let outer = Node::stack().width(BOX * s).height(BOX * s);
    let boxed = if checked {
        outer
            .fill(c.accent, BOX_RADIUS * s)
            .child(Node::row().fill(c.on_accent, 1.0 * s).inset(
                (BOX - MARK) / 2.0 * s,
                (BOX - MARK) / 2.0 * s,
                (BOX - MARK) / 2.0 * s,
                (BOX - MARK) / 2.0 * s,
            ))
    } else {
        outer.fill(c.raised, BOX_RADIUS * s).border(s, c.line)
    };
    let w = (BOX + GAP) * s + font.width(label, Weight::Regular, LABEL_PX * s);
    Node::row()
        .width(w)
        .height(CONTROL_H * s)
        .gap(GAP * s)
        .child(
            Node::column()
                .height(CONTROL_H * s)
                .child(centred(boxed, BOX, s)),
        )
        .child(Node::text(label, Weight::Regular, LABEL_PX * s, c.text))
        .id(id)
        .focusable()
}

/// `node`, `size` logical px high, centred in a [`CONTROL_H`] column.
fn centred(node: Node, size: f32, s: f32) -> Node {
    Node::column()
        .height(CONTROL_H * s)
        .child(Node::row().height((CONTROL_H - size) / 2.0 * s))
        .child(node)
}

/// A row of tabs, one per label, each a hit and focus target: `first + i` is
/// tab `i`'s id. The `active` tab is raised with an accent underline and
/// primary text; the others are muted. An `active` past the last tab
/// leaves none active. A tab whose id would overflow gets no id. Each tab is as wide as its label and
/// the padding, measured with `font`.
pub fn tabs(skin: Skin, font: &UiText, first: Id, labels: &[&str], active: usize) -> Node {
    let Skin {
        chrome: c,
        scale: s,
    } = skin;
    let tab = |i: usize, label: &&str| {
        let on = i == active;
        let w = font.width(label, Weight::Medium, LABEL_PX * s) + 2.0 * TAB_PAD * s;
        let text = Node::text(
            *label,
            Weight::Medium,
            LABEL_PX * s,
            if on { c.text } else { c.muted },
        )
        .inset(TAB_PAD * s, 0.0, TAB_PAD * s, 0.0);
        let mut tab = Node::stack().width(w).height(CONTROL_H * s);
        if on {
            tab = tab.fill(c.raised, TAB_RADIUS * s);
        }
        tab = tab.child(text);
        if on {
            tab = tab.child(Node::row().fill(c.accent, 0.0).inset(
                TAB_PAD * s,
                (CONTROL_H - UNDERLINE) * s,
                TAB_PAD * s,
                0.0,
            ));
        }
        // An id past `Id::MAX` would wrap onto another target: such a tab
        // is drawn but is neither hit nor focusable.
        match Id::try_from(i).ok().and_then(|i| first.checked_add(i)) {
            Some(id) => tab.id(id).focusable(),
            None => tab,
        }
    };
    Node::row()
        .height(CONTROL_H * s)
        .children(labels.iter().enumerate().map(|(i, l)| tab(i, l)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Rect, Theme, compose};

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    fn laid(root: &Node, font: &UiText) -> rusty_render::Frame {
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 400.0,
            h: 60.0,
        };
        compose(root, whole, font)
    }

    #[test]
    fn tab_ids_do_not_wrap_and_an_out_of_range_active_marks_none() {
        let (c, font) = (chrome(), UiText::embedded().expect("fonts"));
        let skin = Skin::new(&c, 1.0);
        let near_max = tabs(skin, &font, Id::MAX - 1, &["a", "b", "c"], 9);
        let frame = laid(&near_max, &font);
        let ids: Vec<Id> = frame.hits.iter().map(|h| h.id).collect();
        assert_eq!(
            ids.len(),
            2,
            "the third tab would wrap, so it has no target"
        );
        assert!(ids.contains(&(Id::MAX - 1)) && ids.contains(&Id::MAX));
        let none = laid(&tabs(skin, &font, 1, &["a", "b"], 5), &font);
        let one = laid(&tabs(skin, &font, 1, &["a", "b"], 0), &font);
        assert!(none.scene != one.scene, "active changes the paint");
    }

    #[test]
    fn a_checkbox_is_one_target_over_its_box_and_label_and_checking_changes_it() {
        let (c, font) = (chrome(), UiText::embedded().expect("fonts"));
        let skin = Skin::new(&c, 1.0);
        // A root fills what it is laid out in, so the checkbox sits in a row
        // with room to spare, as it would in a form.
        let in_row = |on| {
            let root = Node::row()
                .child(checkbox(skin, &font, 9, "Reduce motion", on))
                .child(Node::row().grow(1.0));
            laid(&root, &font)
        };
        let (off, on) = (in_row(false), in_row(true));
        assert_eq!(off.focus, vec![9]);
        // The box and the label both hit the one id.
        assert_eq!(off.hit_test(6.0, 14.0), Some(9));
        assert_eq!(off.hit_test(60.0, 14.0), Some(9));
        assert_eq!(off.hit_test(300.0, 14.0), None);
        assert_ne!(off.scene, on.scene);
        assert_eq!(
            off.hits, on.hits,
            "checking changes the look, not the targets"
        );
    }

    #[test]
    fn tabs_are_numbered_from_the_first_id_and_the_active_one_looks_different() {
        let (c, font) = (chrome(), UiText::embedded().expect("fonts"));
        let skin = Skin::new(&c, 1.0);
        let labels = ["General", "Keys", "About"];
        let a = laid(&tabs(skin, &font, 100, &labels, 0), &font);
        let b = laid(&tabs(skin, &font, 100, &labels, 1), &font);
        assert_eq!(a.focus, vec![100, 101, 102]);
        assert_ne!(a.scene, b.scene);
        assert_eq!(a.hits, b.hits, "the active tab keeps its place");
        // Each tab's box is its label's width and the padding; they sit left to right.
        let x = |f: &rusty_render::Frame, id| f.hits.iter().find(|h| h.id == id).map(|h| h.rect);
        let (g, k) = (x(&a, 100).expect("tab 0"), x(&a, 101).expect("tab 1"));
        assert!(g.x + g.w <= k.x + 0.5, "tabs do not overlap");
        assert_eq!(a.hit_test(g.x + 3.0, 14.0), Some(100));
        assert_eq!(a.hit_test(k.x + 3.0, 14.0), Some(101));
    }

    #[test]
    fn the_kit_scales_with_the_skin() {
        let (c, font) = (chrome(), UiText::embedded().expect("fonts"));
        let one = laid(&tabs(Skin::new(&c, 1.0), &font, 1, &["A"], 0), &font);
        let two = laid(&tabs(Skin::new(&c, 2.0), &font, 1, &["A"], 0), &font);
        assert!(two.hits[0].rect.w > one.hits[0].rect.w * 1.5);
        assert_eq!(two.hits[0].rect.h, 2.0 * one.hits[0].rect.h);
    }
}
