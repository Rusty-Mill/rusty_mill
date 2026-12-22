//! The stroke icon set: the pack's 16-unit icons as a typed [`Icon`], drawn
//! as `rusty_render` vector strokes so the CPU painter, the wgpu batch and
//! wasm give the same pixels. The vector primitives stay in `rusty_render`;
//! the set is UI content.

use rusty_render::paint::icons as p;
use rusty_render::vector::{Transform, bounds, path_lines};
use rusty_render::{Item, Rect};
use std::sync::Arc;

/// An icon of the pack, by what it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Alert,
    Branch,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Clients,
    Close,
    Cross,
    Eye,
    File,
    Float,
    Folder,
    Inbox,
    Maximize,
    Minimize,
    Pause,
    Plus,
    Search,
    Server,
    Zoom,
}

impl Icon {
    /// Every icon, in name order.
    pub const ALL: [Icon; 21] = [
        Icon::Alert,
        Icon::Branch,
        Icon::Check,
        Icon::ChevronDown,
        Icon::ChevronLeft,
        Icon::ChevronRight,
        Icon::Clients,
        Icon::Close,
        Icon::Cross,
        Icon::Eye,
        Icon::File,
        Icon::Float,
        Icon::Folder,
        Icon::Inbox,
        Icon::Maximize,
        Icon::Minimize,
        Icon::Pause,
        Icon::Plus,
        Icon::Search,
        Icon::Server,
        Icon::Zoom,
    ];

    /// The icon's SVG path in the pack's 16-unit box.
    pub const fn path(self) -> &'static str {
        match self {
            Icon::Alert => p::ALERT,
            Icon::Branch => p::BRANCH,
            Icon::Check => p::CHECK,
            Icon::ChevronDown => p::CHEVRON_DOWN,
            Icon::ChevronLeft => p::CHEVRON_LEFT,
            Icon::ChevronRight => p::CHEVRON_RIGHT,
            Icon::Clients => p::CLIENTS,
            Icon::Close => p::CLOSE,
            Icon::Cross => p::CROSS,
            Icon::Eye => p::EYE,
            Icon::File => p::FILE,
            Icon::Float => p::FLOAT,
            Icon::Folder => p::FOLDER,
            Icon::Inbox => p::INBOX,
            Icon::Maximize => p::MAXIMIZE,
            Icon::Minimize => p::MINIMIZE,
            Icon::Pause => p::PAUSE,
            Icon::Plus => p::PLUS,
            Icon::Search => p::SEARCH,
            Icon::Server => p::SERVER,
            Icon::Zoom => p::ZOOM,
        }
    }

    /// The icon's polylines `size` px square at `(x, y)`. A negative `size`
    /// mirrors the icon, as the vector transform does.
    fn lines(self, x: f32, y: f32, size: f32) -> Arc<Vec<Vec<(f32, f32)>>> {
        let k = size / 16.0;
        let t = Transform::translate(x, y).after(&Transform::scale(k, k));
        Arc::new(path_lines(self.path(), &t))
    }

    /// The icon as a stroke `size` px square at `(x, y)`, `width` px wide at
    /// that size, with round caps and joins.
    pub fn stroke(self, x: f32, y: f32, size: f32, width: f32, color: u32) -> Item {
        Item::Stroke {
            lines: self.lines(x, y, size),
            width,
            color,
        }
    }

    /// A box holding every pixel [`Self::stroke`] paints, antialiased edge
    /// included: the vector contract's own bounds of the stroked path.
    pub fn bounds(self, x: f32, y: f32, size: f32, width: f32) -> Rect {
        bounds(&self.lines(x, y, size), width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Pixmap, Scene, UiText};

    const BG: u32 = 0x14161A;
    const FG: u32 = 0xE6E8EB;

    #[test]
    fn every_icon_has_a_distinct_path_and_draws() {
        let mut paths: Vec<&str> = Icon::ALL.iter().map(|i| i.path()).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), Icon::ALL.len(), "no two icons share a path");
        for icon in Icon::ALL {
            let Item::Stroke { lines, .. } = icon.stroke(10.0, 20.0, 32.0, 2.0, FG) else {
                panic!("{icon:?} is not a stroke");
            };
            assert!(!lines.is_empty(), "{icon:?} draws nothing");
        }
    }

    /// Every pixel the stroke paints lies inside `bounds`: fractional and
    /// tiny sizes, thin and wide strokes, and mirrored (negative) sizes.
    #[test]
    fn bounds_hold_every_painted_pixel() {
        let mut font = UiText::embedded().expect("fonts");
        let cases = [
            (10.0, 10.0, 0.1, 0.1),
            (9.3, 11.7, 13.4, 0.5),
            (20.0, 20.0, 16.0, 6.0),
            (30.0, 30.0, -16.0, 1.5),
            (24.5, 8.25, -7.3, 2.0),
        ];
        for icon in Icon::ALL {
            for (x, y, size, width) in cases {
                let mut pix = Pixmap::new(48, 48, BG);
                let scene = Scene {
                    items: vec![icon.stroke(x, y, size, width, FG)],
                };
                scene.paint(&mut pix, &mut font);
                let b = icon.bounds(x, y, size, width);
                assert!(b.w >= 0.0 && b.h >= 0.0, "{icon:?}: negative box");
                for (i, &p) in pix.pixels().iter().enumerate() {
                    let (px, py) = ((i % 48) as f32 + 0.5, (i / 48) as f32 + 0.5);
                    let inside = px >= b.x && py >= b.y && px <= b.x + b.w && py <= b.y + b.h;
                    assert!(
                        p == BG || inside,
                        "{icon:?} at ({x}, {y}) size {size} width {width}: pixel ({px}, {py}) painted outside {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_stroked_icon_matches_the_pixmap_icon_painter() {
        let mut font = UiText::embedded().expect("fonts");
        for icon in Icon::ALL {
            let scene = Scene {
                items: vec![icon.stroke(8.0, 8.0, 16.0, 1.5, FG)],
            };
            let mut via_item = Pixmap::new(32, 32, BG);
            scene.paint(&mut via_item, &mut font);
            let mut direct = Pixmap::new(32, 32, BG);
            direct.icon(icon.path(), 8.0, 8.0, 16.0, 1.5, FG);
            assert_eq!(
                via_item.pixels(),
                direct.pixels(),
                "{icon:?}: the stroke item and Pixmap::icon differ"
            );
        }
    }
}
