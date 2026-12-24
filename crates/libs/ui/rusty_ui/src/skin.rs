//! Chrome tokens with the scale they are drawn at.

use rusty_render::Chrome;

/// Chrome tokens with the scale they are drawn at: what a painter needs to
/// size and colour a tab. Distinct from `widgets::Look` (a control's state).
#[derive(Clone, Copy, Debug)]
pub struct Skin<'a> {
    pub chrome: &'a Chrome,
    pub scale: f32,
}

impl<'a> Skin<'a> {
    /// Side margin shared by the tab painters, in logical px.
    pub const MARGIN: f32 = 16.0;

    pub fn new(chrome: &'a Chrome, scale: f32) -> Self {
        Self { chrome, scale }
    }

    /// `v` logical px as device px.
    pub fn px(self, v: f32) -> f32 {
        v * self.scale
    }

    /// [`Self::MARGIN`] as device px.
    pub fn margin(self) -> f32 {
        self.px(Self::MARGIN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::Theme;

    #[test]
    fn a_skin_scales_px_and_the_shared_margin() {
        let c = Chrome::from_theme(&Theme::default());
        let k = Skin::new(&c, 1.5);
        assert_eq!(k.px(10.0), 15.0);
        assert_eq!(k.margin(), 24.0);
        assert_eq!(Skin::new(&c, 1.0).margin(), Skin::MARGIN);
    }
}
