//! The seam for a tab the window hosts but does not own: the strip draws its label, the window routes its
//! keys and repaints to it, and its worker threads reach it through a
//! [`Poster`]. The hosting app supplies the implementor.

use std::any::Any;
use std::time::Instant;

use super::chrome::Chrome;
use super::paint::Pixmap;
use super::window::UserEvent;
use winit::event_loop::EventLoopProxy;
use winit::window::WindowId;

/// A key the window gives an open tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKey {
    Up,
    Down,
    /// Approve the selected decision.
    Approve,
    /// Enter: open, or go back. Never an approval: a tab that has nothing to
    /// open ignores it.
    Enter,
    /// Left: the previous column.
    Left,
    /// Right: the next column.
    Right,
    /// R: read again.
    Refresh,
    /// P: cycle to the next choice, such as a project.
    Cycle,
    /// Backspace: delete the last typed character. Sent only while the tab
    /// [captures text](ExternalTab::captures_text).
    Backspace,
    /// Esc: discard what is being typed. Sent only while the tab captures
    /// text; otherwise Esc does nothing (D105).
    Escape,
    /// Button `n` of [`TabConfirm::buttons`] was pressed; `0` is Cancel
    /// (also Esc or a click off the panel).
    Pick(usize),
}

/// A pointer event over an open tab's page, in the page's own px: `(0, 0)` is
/// its top-left. A neutral type, so rusty_term needs no UI-host dependency to
/// forward input to a tab (D1209).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TabPointer {
    /// The pointer moved over the page.
    Move { x: f32, y: f32 },
    /// The left button went down over the page.
    Press { x: f32, y: f32 },
    /// The left button came up; `x` and `y` may lie outside the page.
    Release { x: f32, y: f32 },
    /// A wheel turn of `dy` px, positive scrolling the content up (the sign
    /// `rusty_render`'s `Input::Scroll` uses).
    Wheel { x: f32, y: f32, dy: f32 },
}

/// A confirm the tab asks the window to show (gui-design D19, D58): the
/// window draws it as its own popover and answers with [`TabKey::Pick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabConfirm {
    pub title: String,
    pub body: String,
    /// Left to right; the first cancels and has focus, `lead` is primary.
    pub buttons: Vec<String>,
    pub lead: usize,
}

/// What waits on a tab, shown as a chip in the strip: the count, and the
/// tab's own words for it ("3 decisions waiting"). The strip falls back
/// to the count alone where the words do not fit. `None` from
/// [`ExternalTab::badge`] draws no chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub count: usize,
    pub label: String,
}

/// Where a tab's worker thread sends its result: back to the tab's own
/// window, as the `payload` of [`ExternalTab::event`].
#[derive(Clone)]
pub struct Poster {
    proxy: EventLoopProxy<UserEvent>,
    id: WindowId,
    /// The tab's place among the window's hosted tabs.
    tab: usize,
}

impl Poster {
    pub(crate) fn new(proxy: EventLoopProxy<UserEvent>, id: WindowId, tab: usize) -> Self {
        Self { proxy, id, tab }
    }

    /// Send `payload` to the tab; lost silently if the loop has ended.
    pub fn post(&self, payload: Box<dyn Any + Send>) {
        let _ = self
            .proxy
            .send_event(UserEvent::Tab(self.id, self.tab, payload));
    }
}

/// A tab in the window's strip with a page of its own under it.
pub trait ExternalTab {
    /// The strip label.
    fn title(&self) -> &'static str;
    /// What waits on the tab, for the strip chip; `None`: nothing, no chip.
    fn badge(&self) -> Option<Badge> {
        None
    }
    /// The confirm to show now, if the tab wants one.
    fn confirm(&self) -> Option<TabConfirm> {
        None
    }
    /// The window is up: start whatever the chip needs (a first read),
    /// so it shows without the tab ever being opened (D53, D129).
    fn start(&mut self, _poster: &Poster) {}
    /// The window's timers ran at `now`: start whatever is due (the chip's
    /// next read) and say when to run them again; `None`: no need.
    fn tick(&mut self, _now: Instant, _poster: &Poster) -> Option<Instant> {
        None
    }
    /// Whether a settings page or menu covers the window; told before each
    /// [`tick`](Self::tick). A covered page is not seen: poll nothing for it.
    fn covered(&mut self, _covered: bool) {}
    /// Whether the tab's page is the one shown.
    fn is_open(&self) -> bool;
    /// Show the page.
    fn open(&mut self, poster: &Poster);
    /// Hide the page and drop anything still out.
    fn close(&mut self);
    /// A key while open; the rest are dropped by the window.
    fn key(&mut self, key: TabKey, poster: &Poster);
    /// A pointer event over the open page. Default: ignored, so a tab that
    /// only reads keys is unchanged.
    fn pointer(&mut self, _pointer: TabPointer, _poster: &Poster) {}
    /// Whether the tab is taking typed text (a compose box has focus). While
    /// true the window gives it every printable key and IME
    /// commit through [`text`](Self::text), plus [`TabKey::Backspace`] and
    /// [`TabKey::Escape`], and the command letters (A, R, P) are text.
    fn captures_text(&self) -> bool {
        false
    }
    /// Typed or IME-committed text (paste is not routed yet); called only while
    /// [`captures_text`](Self::captures_text) is true.
    fn text(&mut self, _text: &str, _poster: &Poster) {}
    /// A payload the tab posted through its [`Poster`].
    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster);
    /// Paint for `chrome` at `scale` in a window `view` px wide and high.
    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32));
    /// The last painting and its place in window px, while open.
    fn painted(&self) -> Option<(&Pixmap, (usize, usize))>;
}
