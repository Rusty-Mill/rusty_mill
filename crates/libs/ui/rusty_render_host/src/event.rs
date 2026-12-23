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
        assert_eq!(at(HostEvent::Key(HostKey::Other)), None);
        assert_eq!(at(HostEvent::Resize { w: 1.0, h: 1.0 }), None);
        assert_eq!(at(HostEvent::Scale(2.0)), None);
        assert_eq!(at(HostEvent::Flags(Flags::default())), None);
    }
}
