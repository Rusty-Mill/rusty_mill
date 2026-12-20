//! The CPU presenter: a [`Frame`] rasterized by `rusty_render` and shown
//! through softbuffer. Plug it into [`crate::shell::App::present`].
//!
//! Every present repaints the whole window. Frames are on demand (an idle
//! window draws nothing), so damage tracking waits for a measured need.

use std::num::NonZeroU32;
use std::sync::Arc;

use rusty_render::{Frame, Pixmap, UiText};
use winit::window::Window;

/// What can stop a frame reaching the screen.
#[derive(Debug)]
pub enum Error {
    /// The OS refused the surface.
    Surface(softbuffer::SoftBufferError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Surface(e) => write!(f, "cpu presenter: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<softbuffer::SoftBufferError> for Error {
    fn from(e: softbuffer::SoftBufferError) -> Self {
        Error::Surface(e)
    }
}

/// Shows frames in one window.
pub struct CpuPresenter {
    // The context must outlive the surface, so it is held alongside it.
    _context: softbuffer::Context<Arc<Window>>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    /// The colour under the scene (`0x00RRGGBB`).
    background: u32,
}

impl CpuPresenter {
    pub fn new(window: Arc<Window>, background: u32) -> Result<Self, Error> {
        let context = softbuffer::Context::new(window.clone())?;
        let surface = softbuffer::Surface::new(&context, window)?;
        Ok(Self {
            _context: context,
            surface,
            background,
        })
    }

    /// Draw `frame` over the background and show it. `size` is the window's
    /// physical size; an empty one draws nothing.
    pub fn present(
        &mut self,
        frame: &Frame,
        font: &mut UiText,
        size: (u32, u32),
    ) -> Result<(), Error> {
        let (Some(w), Some(h)) = (NonZeroU32::new(size.0), NonZeroU32::new(size.1)) else {
            return Ok(());
        };
        self.surface.resize(w, h)?;
        let pixmap = rasterize(frame, font, size, self.background);
        let mut buffer = self.surface.buffer_mut()?;
        copy(&pixmap, &mut buffer);
        buffer.present()?;
        Ok(())
    }
}

/// The window-free part of a present: the frame's scene over `background`.
fn rasterize(frame: &Frame, font: &mut UiText, size: (u32, u32), background: u32) -> Pixmap {
    let mut pixmap = Pixmap::new(size.0 as usize, size.1 as usize, background);
    frame.scene.paint(&mut pixmap, font);
    pixmap
}

/// Pixmap pixels into a softbuffer buffer, which wants `0x00RRGGBB`.
fn copy(pixmap: &Pixmap, buffer: &mut [u32]) {
    for (out, &px) in buffer.iter_mut().zip(pixmap.pixels()) {
        *out = px & 0x00FF_FFFF;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Node, Rect, compose};

    const BG: u32 = 0x0010_2030;
    const RED: u32 = 0x00FF_0000;

    fn frame() -> Frame {
        let tree = Node::column().child(Node::row().fill(RED, 0.0).width(4.0).height(4.0));
        let area = Rect {
            x: 0.0,
            y: 0.0,
            w: 8.0,
            h: 8.0,
        };
        compose(&tree, area, &UiText::embedded().expect("fonts"))
    }

    #[test]
    fn the_scene_is_drawn_over_the_background() {
        let mut font = UiText::embedded().expect("fonts");
        let pixmap = rasterize(&frame(), &mut font, (8, 8), BG);
        assert_eq!((pixmap.width, pixmap.height), (8, 8));
        assert_eq!(pixmap.pixels()[0], RED, "the box covers the corner");
        assert_eq!(pixmap.pixels()[7 * 8 + 7], BG, "the rest is background");
    }

    #[test]
    fn copy_drops_the_high_byte_and_stops_at_the_shorter_side() {
        let mut pixmap = Pixmap::new(2, 1, 0xFF12_3456);
        pixmap.pixels_mut()[1] = 0xFF00_0000;
        let mut buffer = [0xAAAA_AAAA; 3];
        copy(&pixmap, &mut buffer);
        assert_eq!(buffer, [0x0012_3456, 0x0000_0000, 0xAAAA_AAAA]);
    }
}
