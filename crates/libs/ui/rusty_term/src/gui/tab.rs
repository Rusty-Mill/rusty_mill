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
pub(crate) enum TabKey {
    Up,
    Down,
}

/// Where a tab's worker thread sends its result: back to the tab's own
/// window, as the `payload` of [`ExternalTab::event`].
#[derive(Clone)]
pub(crate) struct Poster {
    proxy: EventLoopProxy<UserEvent>,
    id: WindowId,
}

impl Poster {
    pub(crate) fn new(proxy: EventLoopProxy<UserEvent>, id: WindowId) -> Self {
        Self { proxy, id }
    }

    /// Send `payload` to the tab; lost silently if the loop has ended.
    pub(crate) fn post(&self, payload: Box<dyn Any + Send>) {
        let _ = self.proxy.send_event(UserEvent::Tab(self.id, payload));
    }
}

/// A tab in the window's strip with a page of its own under it.
pub(crate) trait ExternalTab {
    /// The strip label.
    fn title(&self) -> &'static str;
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
