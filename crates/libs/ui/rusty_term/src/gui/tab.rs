//! The seam for a tab the window hosts but does not own (Wheelhouse
//! decision `tab-seam`): the strip draws its label, the window routes its
//! keys and repaints to it, and its worker threads reach it through a
//! [`Poster`]. The "let em loose" tab is the first implementor.

use std::any::Any;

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
    /// Button `n` of [`TabConfirm::buttons`] was pressed; `0` is Cancel
    /// (also Esc or a click off the panel).
    Pick(usize),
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

/// A count the tab shows in a chip in the strip while it has something
/// waiting: "{count} {singular|plural} waiting". `None` from
/// [`ExternalTab::badge`] draws no chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Badge {
    pub count: usize,
    pub singular: &'static str,
    pub plural: &'static str,
}

impl Badge {
    /// The chip's text.
    pub fn label(&self) -> String {
        let word = if self.count == 1 {
            self.singular
        } else {
            self.plural
        };
        format!("{} {word} waiting", self.count)
    }
}

/// Where a tab's worker thread sends its result: back to the tab's own
/// window, as the `payload` of [`ExternalTab::event`].
#[derive(Clone)]
pub struct Poster {
    proxy: EventLoopProxy<UserEvent>,
    id: WindowId,
}

impl Poster {
    pub(crate) fn new(proxy: EventLoopProxy<UserEvent>, id: WindowId) -> Self {
        Self { proxy, id }
    }

    /// Send `payload` to the tab; lost silently if the loop has ended.
    pub fn post(&self, payload: Box<dyn Any + Send>) {
        let _ = self.proxy.send_event(UserEvent::Tab(self.id, payload));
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
    /// Whether the tab's page is the one shown.
    fn is_open(&self) -> bool;
    /// Show the page.
    fn open(&mut self, poster: &Poster);
    /// Hide the page and drop anything still out.
    fn close(&mut self);
    /// A key while open; the rest are dropped by the window.
    fn key(&mut self, key: TabKey, poster: &Poster);
    /// A payload the tab posted through its [`Poster`].
    fn event(&mut self, payload: Box<dyn Any + Send>, poster: &Poster);
    /// Paint for `chrome` at `scale` in a window `view` px wide and high.
    fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32));
    /// The last painting and its place in window px, while open.
    fn painted(&self) -> Option<(&Pixmap, (usize, usize))>;
}
