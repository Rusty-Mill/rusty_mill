use crate::event::HostEvent;
use crate::frames::Frames;
use rusty_render::{Flags, Frame};
use rusty_ui::{Act, Focus, Msg, Route};

/// The state a window shell keeps for one window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Host {
    /// The window's size in physical px.
    pub size: (f32, f32),
    pub scale: f32,
    pub flags: Flags,
    pub focus: Focus,
    pub frames: Frames,
}

impl Host {
    pub fn new(size: (f32, f32), scale: f32, flags: Flags) -> Self {
        Self {
            size,
            scale,
            flags,
            focus: Focus::default(),
            frames: Frames::default(),
        }
    }

    /// Apply one event against the last composed `frame`. Returns the message
    /// for the controller, if any. Schedules a frame only when something the
    /// user can see changed: a new size, scale or flags (invalid or repeated
    /// values change nothing), a message, or focus.
    /// A wheel turn over nothing that scrolls, or an unmapped key, costs none.
    pub fn handle(&mut self, event: HostEvent, frame: &Frame) -> Option<Msg> {
        match event {
            HostEvent::Resize { w, h }
                if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 && (w, h) != self.size =>
            {
                self.size = (w, h);
                self.frames.request();
            }
            HostEvent::Scale(s) if s.is_finite() && s > 0.0 && s != self.scale => {
                self.scale = s;
                self.frames.request();
            }
            HostEvent::Flags(flags) if flags != self.flags => {
                self.flags = flags;
                self.frames.request();
            }
            _ => {}
        }
        let before = self.focus.owner();
        let msg = event
            .input()
            .and_then(|input| frame.route(&mut self.focus, input))
            // A key that lands before the redraw that reveals a scrolled-off
            // control cannot press it: Activate reaches only what the frame shows.
            .filter(|m| m.act != Act::Activate || frame.hits.iter().any(|h| h.id == m.id));
        if msg.is_some() || self.focus.owner() != before {
            self.frames.request();
        }
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::HostKey;
    use crate::frames::Next;
    use rusty_render::{Node, Rect, UiText, compose};
    use rusty_ui::Act;
    use std::time::Duration;

    const T0: Duration = Duration::ZERO;

    /// Two focusable rows in a scroll box.
    fn frame() -> Frame {
        let font = UiText::embedded().expect("fonts");
        let tree = Node::column()
            .id(9)
            .scroll(0.0)
            .child(Node::row().id(1).focusable().height(30.0))
            .child(Node::row().id(2).focusable().height(30.0));
        compose(
            &tree,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            &font,
        )
    }

    fn idle_host() -> Host {
        let mut h = Host::new((100.0, 100.0), 1.0, Flags::default());
        h.frames.drawn(T0);
        h
    }

    #[test]
    fn escape_arrows_and_pointer_phases_reach_the_app() {
        let (f, mut h) = (frame(), Host::new((100.0, 100.0), 1.0, Flags::default()));
        h.handle(HostEvent::Key(HostKey::Tab), &f);
        let told = |m: Option<rusty_ui::Msg>| m.map(|m| (m.id, m.act));
        assert_eq!(
            told(h.handle(HostEvent::Key(HostKey::Escape), &f)),
            Some((1, Act::Key(rusty_ui::Key::Escape)))
        );
        assert_eq!(
            told(h.handle(HostEvent::Key(HostKey::Down), &f)),
            Some((1, Act::Key(rusty_ui::Key::Down)))
        );
        let (x, y) = (5.0, 35.0);
        assert_eq!(
            told(h.handle(HostEvent::Move { x, y }, &f)),
            Some((2, Act::Hover { x, y }))
        );
        assert_eq!(
            told(h.handle(HostEvent::Press { x, y }, &f)),
            Some((2, Act::Press { x, y }))
        );
        assert_eq!(
            told(h.handle(HostEvent::Release { x, y }, &f)),
            Some((2, Act::Release { x, y }))
        );
    }

    #[test]
    fn a_click_routes_to_the_controller_and_asks_for_a_frame() {
        let (mut h, f) = (idle_host(), frame());
        let msg = h.handle(HostEvent::Click { x: 5.0, y: 35.0 }, &f);
        assert_eq!(msg.map(|m| (m.id, m.act)), Some((2, Act::Activate)));
        assert_eq!(h.frames.next(T0), Next::Now);
    }

    #[test]
    fn keys_move_focus_and_that_asks_for_a_frame() {
        let (mut h, f) = (idle_host(), frame());
        assert_eq!(h.handle(HostEvent::Key(HostKey::Tab), &f), None);
        assert_eq!(h.focus.owner(), Some(1));
        assert_eq!(h.frames.next(T0), Next::Now);
        h.frames.drawn(T0);
        let msg = h.handle(HostEvent::Key(HostKey::Enter), &f);
        assert_eq!(msg.map(|m| m.id), Some(1));
    }

    #[test]
    fn events_that_change_nothing_leave_the_window_idle() {
        let (mut h, f) = (idle_host(), frame());
        h.handle(
            HostEvent::Wheel {
                x: 500.0,
                y: 500.0,
                dy: 4.0,
            },
            &f,
        );
        h.handle(HostEvent::Key(HostKey::Other), &f);
        h.handle(HostEvent::Key(HostKey::Enter), &f);
        h.handle(HostEvent::Flags(Flags::default()), &f);
        h.handle(HostEvent::Resize { w: 100.0, h: 100.0 }, &f);
        h.handle(HostEvent::Scale(1.0), &f);
        assert_eq!(h.frames.next(Duration::from_secs(60)), Next::Idle);
    }

    #[test]
    fn size_scale_and_flags_changes_redraw_and_bad_values_are_ignored() {
        let (mut h, f) = (idle_host(), frame());
        h.handle(HostEvent::Resize { w: 0.0, h: 50.0 }, &f);
        h.handle(HostEvent::Scale(f32::NAN), &f);
        h.handle(HostEvent::Scale(-1.0), &f);
        h.handle(HostEvent::Scale(f32::INFINITY), &f);
        h.handle(
            HostEvent::Resize {
                w: f32::INFINITY,
                h: 50.0,
            },
            &f,
        );
        h.handle(
            HostEvent::Resize {
                w: 50.0,
                h: f32::NAN,
            },
            &f,
        );
        assert_eq!((h.size, h.scale), ((100.0, 100.0), 1.0));
        assert_eq!(h.frames.next(T0), Next::Idle);

        h.handle(HostEvent::Resize { w: 200.0, h: 120.0 }, &f);
        assert_eq!(h.size, (200.0, 120.0));
        h.frames.drawn(T0);
        h.handle(HostEvent::Scale(2.0), &f);
        assert_eq!(h.scale, 2.0);
        h.frames.drawn(T0);
        let flags = Flags {
            reduce_motion: true,
            ..Flags::default()
        };
        h.handle(HostEvent::Flags(flags), &f);
        assert_eq!(h.flags, flags);
        assert_eq!(h.frames.next(T0), Next::Now);
    }
}
