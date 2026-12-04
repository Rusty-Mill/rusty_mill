//! An attached window's "let em loose" tab (gui-design D103): closed, or
//! open with its controller and last painting. The window routes the
//! strip tab, keys and repaints here; the board feed is a later slice.

use super::chrome::Chrome;
use super::lel_tab::{Key, Tab};
use super::lel_view::{Painted, paint};
use super::paint::Pixmap;
use super::text::UiText;

/// The strip above the view and the view's inset from it and the sides (D47).
const STRIP_H: f32 = 52.0;
const INSET: f32 = 8.0;

/// What a painting was made for: colours, DPI scale and window size.
type Look = (Chrome, f32, usize, usize);

pub(crate) struct LelUi {
    text: UiText,
    tab: Option<Tab>,
    painted: Option<(Look, Painted)>,
    /// The scale of the last painting, for its place.
    scale: f32,
}

impl LelUi {
    /// A closed tab; `None` if the interface font is broken.
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            text: UiText::embedded()?,
            tab: None,
            painted: None,
            scale: 1.0,
        })
    }

    pub(crate) fn is_open(&self) -> bool {
        self.tab.is_some()
    }

    /// Show the tab with an empty inbox; opening again keeps what it has.
    pub(crate) fn open(&mut self) {
        self.tab.get_or_insert_with(Tab::default);
        self.painted = None;
    }

    pub(crate) fn close(&mut self) {
        self.tab = None;
        self.painted = None;
    }

    /// A key the tab understands. Whether the tab is open to take it; the
    /// call it asks for is dropped until the board feed lands.
    pub(crate) fn key(&mut self, key: Key) -> bool {
        let Some(tab) = &mut self.tab else {
            return false;
        };
        tab.key(key);
        self.painted = None;
        true
    }

    /// Paint for `chrome` at `scale` in a window `view` px wide and high,
    /// unless the last painting is that.
    pub(crate) fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        let Some(tab) = &self.tab else {
            return;
        };
        let look = (chrome, scale, view.0 as usize, view.1 as usize);
        if matches!(&self.painted, Some((l, _)) if *l == look) {
            return;
        }
        self.scale = scale;
        let painted = paint(tab, None, (&chrome, scale), &mut self.text, view);
        self.painted = Some((look, painted));
    }

    /// The last painting and its place, while open.
    pub(crate) fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, painted) = self.painted.as_ref()?;
        let at = (
            (INSET * self.scale).round() as usize,
            ((STRIP_H + INSET) * self.scale).round() as usize,
        );
        Some((&painted.pixmap, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Theme;

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    #[test]
    fn closed_paints_nothing() {
        let mut ui = LelUi::new().expect("font");
        ui.repaint(chrome(), 1.0, (1400.0, 900.0));
        assert!(!ui.is_open() && ui.painted().is_none());
    }

    #[test]
    fn open_paints_under_the_strip_and_close_drops_it() {
        let mut ui = LelUi::new().expect("font");
        ui.open();
        ui.repaint(chrome(), 2.0, (1400.0, 900.0));
        let (_, at) = ui.painted().expect("painted");
        assert_eq!(at, (16, 120));
        ui.close();
        assert!(ui.painted().is_none());
    }

    #[test]
    fn stepping_needs_the_tab_open() {
        let mut ui = LelUi::new().expect("font");
        assert!(!ui.key(Key::Down));
        ui.open();
        assert!(ui.key(Key::Down));
    }
}
