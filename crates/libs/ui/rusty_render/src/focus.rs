//! The one focus owner of a view: which target has the keyboard.

use crate::tree::{Frame, Id};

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

    /// Move to the next focusable target of `frame`, wrapping.
    pub fn next(&mut self, frame: &Frame) {
        self.step(frame, 1);
    }

    /// Move to the previous focusable target of `frame`, wrapping.
    pub fn prev(&mut self, frame: &Frame) {
        self.step(frame, frame.focus.len().saturating_sub(1));
    }

    fn step(&mut self, frame: &Frame, by: usize) {
        let n = frame.focus.len();
        let at = self
            .0
            .and_then(|id| frame.focus.iter().position(|&f| f == id));
        self.0 = match (n, at) {
            (0, _) => None,
            (_, None) => frame.focus.get(if by == 1 { 0 } else { n - 1 }).copied(),
            (_, Some(i)) => Some(frame.focus[(i + by) % n]),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Rect;
    use crate::text::UiText;
    use crate::tree::{Node, compose};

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
}
