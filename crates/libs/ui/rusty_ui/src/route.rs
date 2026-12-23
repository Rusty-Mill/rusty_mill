//! Input routing: what a click, a key or a wheel turn means for a laid-out
//! tree. The host turns its own events (winit, DOM, a terminal key) into an
//! [`Input`]; the controller gets a [`Msg`] and stays a pure `update`.

use crate::focus::Focus;
use rusty_render::{Frame, Id};

/// The keys the tree understands; the host maps its own to these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Move focus forward (Tab).
    Next,
    /// Move focus back (Shift-Tab).
    Prev,
    /// Activate the focused target (Enter, Space).
    Activate,
}

/// One input, in the frame's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Click {
        x: f32,
        y: f32,
    },
    Key(Key),
    /// A wheel turn of `dy` px (positive scrolls content up) at `(x, y)`.
    Scroll {
        x: f32,
        y: f32,
        dy: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Activate,
    Scroll(f32),
}

/// What happened to which target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Msg {
    pub id: Id,
    pub act: Act,
}

/// Input routing over a laid-out [`Frame`], which `rusty_render` leaves to the
/// UI layer.
pub trait Route {
    /// Route `input` through this frame, moving `focus` as a side effect.
    ///
    /// - A click activates the topmost target under it; focus goes to it when
    ///   it is focusable and is cleared otherwise.
    /// - `Key::Next` and `Key::Prev` move focus and say nothing.
    /// - `Key::Activate` activates the focused target if the frame still has it.
    /// - A wheel turn scrolls the innermost scroll box with an id under it.
    fn route(&self, focus: &mut Focus, input: Input) -> Option<Msg>;
}

impl Route for Frame {
    fn route(&self, focus: &mut Focus, input: Input) -> Option<Msg> {
        match input {
            Input::Click { x, y } => {
                let id = self.hit_test(x, y);
                match id.filter(|id| self.focus.contains(id)) {
                    Some(id) => focus.set(id),
                    None => focus.clear(),
                }
                id.map(|id| Msg {
                    id,
                    act: Act::Activate,
                })
            }
            Input::Key(Key::Next) => {
                focus.next(self);
                None
            }
            Input::Key(Key::Prev) => {
                focus.prev(self);
                None
            }
            Input::Key(Key::Activate) => {
                focus
                    .owner()
                    .filter(|id| self.focus.contains(id))
                    .map(|id| Msg {
                        id,
                        act: Act::Activate,
                    })
            }
            Input::Scroll { x, y, dy } => self
                .scrolls
                .iter()
                .rev()
                .find(|h| h.rect.contains(x, y))
                .map(|h| Msg {
                    id: h.id,
                    act: Act::Scroll(dy),
                }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Node, Rect, UiText, compose};

    /// Two focusable buttons stacked, and a scroll box with a button inside,
    /// itself inside an outer scroll box.
    fn frame() -> Frame {
        let font = UiText::embedded().expect("fonts");
        let inner = Node::column()
            .id(30)
            .height(20.0)
            .scroll(0.0)
            .child(Node::row().id(31).focusable().height(40.0));
        let tree = Node::column()
            .id(20)
            .scroll(0.0)
            .child(Node::row().id(1).focusable().height(30.0))
            .child(Node::row().id(2).focusable().height(30.0))
            .child(Node::row().id(3).height(30.0))
            .child(inner);
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        };
        compose(&tree, whole, &font)
    }

    #[test]
    fn a_click_activates_the_target_and_focuses_it_if_it_can() {
        let (f, mut focus) = (frame(), Focus::default());
        let m = f.route(&mut focus, Input::Click { x: 5.0, y: 35.0 });
        assert_eq!(
            m,
            Some(Msg {
                id: 2,
                act: Act::Activate
            })
        );
        assert_eq!(focus.owner(), Some(2));
        // A target that cannot take focus still hears the click, and focus is cleared.
        let m = f.route(&mut focus, Input::Click { x: 5.0, y: 65.0 });
        assert_eq!(
            m,
            Some(Msg {
                id: 3,
                act: Act::Activate
            })
        );
        assert_eq!(focus.owner(), None);
    }

    #[test]
    fn a_click_in_the_gap_says_nothing_and_clears_focus() {
        let (f, mut focus) = (frame(), Focus::default());
        focus.set(1);
        assert_eq!(f.route(&mut focus, Input::Click { x: 500.0, y: 5.0 }), None);
        assert_eq!(focus.owner(), None);
    }

    #[test]
    fn keys_move_focus_and_activate_what_has_it() {
        let (f, mut focus) = (frame(), Focus::default());
        assert_eq!(f.route(&mut focus, Input::Key(Key::Activate)), None);
        assert_eq!(f.route(&mut focus, Input::Key(Key::Next)), None);
        assert_eq!(focus.owner(), Some(1));
        f.route(&mut focus, Input::Key(Key::Next));
        assert_eq!(
            f.route(&mut focus, Input::Key(Key::Activate)),
            Some(Msg {
                id: 2,
                act: Act::Activate
            })
        );
        f.route(&mut focus, Input::Key(Key::Prev));
        assert_eq!(focus.owner(), Some(1));
    }

    #[test]
    fn a_focus_that_left_the_tree_activates_nothing() {
        let (f, mut focus) = (frame(), Focus::default());
        focus.set(99);
        assert_eq!(f.route(&mut focus, Input::Key(Key::Activate)), None);
    }

    #[test]
    fn a_wheel_turn_scrolls_the_innermost_scroll_box_under_it() {
        let (f, mut focus) = (frame(), Focus::default());
        // y 95 is inside the inner box's 20 px view (its top is at y 90).
        let m = f.route(
            &mut focus,
            Input::Scroll {
                x: 5.0,
                y: 95.0,
                dy: 12.0,
            },
        );
        assert_eq!(
            m,
            Some(Msg {
                id: 30,
                act: Act::Scroll(12.0)
            })
        );
        let m = f.route(
            &mut focus,
            Input::Scroll {
                x: 5.0,
                y: 5.0,
                dy: -3.0,
            },
        );
        assert_eq!(
            m,
            Some(Msg {
                id: 20,
                act: Act::Scroll(-3.0)
            })
        );
        assert_eq!(
            f.route(
                &mut focus,
                Input::Scroll {
                    x: 500.0,
                    y: 5.0,
                    dy: 1.0
                }
            ),
            None
        );
    }
}
