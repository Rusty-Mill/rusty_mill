//! Cache a bounded CPU page. Scrolling copies rows, not nodes or glyphs.
use super::project::message;
use rusty_render::{Node, Pixmap, Rect, UiText, compose};
use rusty_ui::{Block, Skin, blocks};

// 32 MiB per page, in addition to the viewport. No unbounded document bitmap.
const MAX_PIXELS: usize = 8 * 1024 * 1024;

pub(super) fn layout(content: &[Block], skin: Skin, font: &mut UiText, width: usize) -> Pixmap {
    let w = width as f32;
    let margin = skin.margin().min(w / 4.);
    let build = |content: &[Block]| {
        let body = blocks(skin, font, w - 2. * margin, content).id(1);
        // Measure the child, not the root (which fills its supplied bounds).
        let root = Node::column().pad(margin).child(body);
        let frame = compose(
            &root,
            Rect {
                x: 0.,
                y: 0.,
                w,
                h: 1.,
            },
            font,
        );
        let height = (frame.hits[0].rect.h + 2. * margin).ceil() as usize;
        (frame.scene, height)
    };
    let (mut scene, mut height) = build(content);
    if height > MAX_PIXELS / width {
        (scene, height) = build(&[message(
            "Preview layout too large. Try a different window size.",
        )]);
    }
    let mut page = Pixmap::new(width, height.min(MAX_PIXELS / width), skin.chrome.base);
    scene.paint(&mut page, font);
    page
}

pub(super) fn visible(page: &Pixmap, offset: usize, height: usize, base: u32) -> Pixmap {
    let start = offset.min(page.height.saturating_sub(height)) * page.width;
    let len = height.min(page.height) * page.width;
    let mut frame = Pixmap::new(page.width, height, base);
    frame.pixels_mut()[..len].copy_from_slice(&page.pixels()[start..start + len]);
    frame
}
