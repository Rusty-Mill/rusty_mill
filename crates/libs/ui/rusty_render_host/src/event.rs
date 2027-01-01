use rusty_render::Flags;
use rusty_ui::{Input, Key};

/// The keys the host understands; the shell maps its own to these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKey {
    Tab,
    /// Shift-Tab.
    BackTab,
    Enter,
    Space,
    Escape,
    Up,
    Down,
    Left,
    Right,
    /// Any other key: the host does not route it.
    Other,
}

/// What a window shell reports, in physical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HostEvent {
    Click {
        x: f32,
        y: f32,
    },
    /// A wheel turn of `dy` px (positive scrolls content up) at `(x, y)`.
    Wheel {
        x: f32,
        y: f32,
        dy: f32,
    },
    Key(HostKey),
    /// The pointer moved to `(x, y)`.
    Move {
        x: f32,
        y: f32,
    },
    /// The primary button went down at `(x, y)`. `Click` still reports the
    /// same press as an activation.
    Press {
        x: f32,
        y: f32,
    },
    /// The primary button came up at `(x, y)`.
    Release {
        x: f32,
        y: f32,
    },
    Resize {
        w: f32,
        h: f32,
    },
    /// The DPI scale changed.
    Scale(f32),
    /// The OS accessibility settings changed.
    Flags(Flags),
}

impl HostEvent {
    /// The routable input this event carries, if it is one.
    pub fn input(self) -> Option<Input> {
        match self {
            Self::Click { x, y } => Some(Input::Click { x, y }),
            Self::Wheel { x, y, dy } => Some(Input::Scroll { x, y, dy }),
            Self::Key(HostKey::Tab) => Some(Input::Key(Key::Next)),
            Self::Key(HostKey::BackTab) => Some(Input::Key(Key::Prev)),
            Self::Key(HostKey::Enter | HostKey::Space) => Some(Input::Key(Key::Activate)),
            Self::Key(HostKey::Escape) => Some(Input::Key(Key::Escape)),
            Self::Key(HostKey::Up) => Some(Input::Key(Key::Up)),
            Self::Key(HostKey::Down) => Some(Input::Key(Key::Down)),
            Self::Key(HostKey::Left) => Some(Input::Key(Key::Left)),
            Self::Key(HostKey::Right) => Some(Input::Key(Key::Right)),
            Self::Move { x, y } => Some(Input::Move { x, y }),
            Self::Press { x, y } => Some(Input::Press { x, y }),
            Self::Release { x, y } => Some(Input::Release { x, y }),
            Self::Key(HostKey::Other) | Self::Resize { .. } | Self::Scale(_) | Self::Flags(_) => {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_and_keys_become_inputs_and_the_rest_do_not() {
        let at = |e: HostEvent| e.input();
        assert_eq!(
            at(HostEvent::Click { x: 1.0, y: 2.0 }),
            Some(Input::Click { x: 1.0, y: 2.0 })
        );
        assert_eq!(
            at(HostEvent::Wheel {
                x: 1.0,
                y: 2.0,
                dy: 3.0
            }),
            Some(Input::Scroll {
                x: 1.0,
                y: 2.0,
                dy: 3.0
            })
        );
        assert_eq!(
            at(HostEvent::Key(HostKey::Tab)),
            Some(Input::Key(Key::Next))
        );
        assert_eq!(
            at(HostEvent::Key(HostKey::BackTab)),
            Some(Input::Key(Key::Prev))
        );
        assert_eq!(
            at(HostEvent::Key(HostKey::Enter)),
            Some(Input::Key(Key::Activate))
        );
        assert_eq!(
            at(HostEvent::Key(HostKey::Space)),
            Some(Input::Key(Key::Activate))
        );
        for (k, want) in [
            (HostKey::Escape, Key::Escape),
            (HostKey::Up, Key::Up),
            (HostKey::Down, Key::Down),
            (HostKey::Left, Key::Left),
            (HostKey::Right, Key::Right),
        ] {
            assert_eq!(at(HostEvent::Key(k)), Some(Input::Key(want)));
        }
        assert_eq!(
            at(HostEvent::Move { x: 1.0, y: 2.0 }),
            Some(Input::Move { x: 1.0, y: 2.0 })
        );
        assert_eq!(
            at(HostEvent::Press { x: 1.0, y: 2.0 }),
            Some(Input::Press { x: 1.0, y: 2.0 })
        );
        assert_eq!(
            at(HostEvent::Release { x: 1.0, y: 2.0 }),
            Some(Input::Release { x: 1.0, y: 2.0 })
        );
        assert_eq!(at(HostEvent::Key(HostKey::Other)), None);
        assert_eq!(at(HostEvent::Resize { w: 1.0, h: 1.0 }), None);
        assert_eq!(at(HostEvent::Scale(2.0)), None);
        assert_eq!(at(HostEvent::Flags(Flags::default())), None);
    }
}
