//! A shelf packer for glyph bitmaps. Pure bookkeeping: the texture itself
//! lives in [`crate::gpu`].

use std::collections::HashMap;
use std::rc::Rc;

use rusty_render::glyph::Glyph;

/// Where a glyph's bitmap sits in the atlas, in texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub x: u32,
    pub y: u32,
}

/// What [`Atlas::place`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    /// Already uploaded.
    Old(Slot),
    /// Newly reserved: its bitmap must be uploaded.
    New(Slot),
    /// No room left.
    Full,
}

/// Glyphs are keyed by the `Rc` that `UiText` caches them in. The atlas keeps
/// a clone of each, so an address is never reused while it is a key.
pub(crate) struct Atlas {
    size: u32,
    x: u32,
    y: u32,
    row: u32,
    slots: HashMap<usize, Slot>,
    held: Vec<Rc<Glyph>>,
}

impl Atlas {
    pub fn new(size: u32) -> Self {
        Self {
            size,
            x: 0,
            y: 0,
            row: 0,
            slots: HashMap::new(),
            held: Vec::new(),
        }
    }

    /// Forget every glyph; the next frame uploads what it needs afresh.
    pub fn reset(&mut self) {
        *self = Self::new(self.size);
    }

    /// The slot for `glyph`, reserving one on first sight.
    pub fn place(&mut self, glyph: &Rc<Glyph>) -> Placed {
        let key = Rc::as_ptr(glyph) as usize;
        if let Some(&slot) = self.slots.get(&key) {
            return Placed::Old(slot);
        }
        let (w, h) = (glyph.width as u32, glyph.height as u32);
        if w > self.size || h > self.size {
            return Placed::Full;
        }
        if self.x + w > self.size {
            self.x = 0;
            self.y += self.row;
            self.row = 0;
        }
        if self.y + h > self.size {
            return Placed::Full;
        }
        let slot = Slot {
            x: self.x,
            y: self.y,
        };
        self.x += w;
        self.row = self.row.max(h);
        self.slots.insert(key, slot);
        self.held.push(Rc::clone(glyph));
        Placed::New(slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(w: usize, h: usize) -> Rc<Glyph> {
        Rc::new(Glyph {
            width: w,
            height: h,
            coverage: vec![255; w * h],
            ..Glyph::blank()
        })
    }

    #[test]
    fn a_glyph_is_placed_once_and_found_again() {
        let mut a = Atlas::new(64);
        let g = glyph(8, 10);
        let Placed::New(slot) = a.place(&g) else {
            panic!("new")
        };
        assert_eq!(a.place(&g), Placed::Old(slot));
    }

    #[test]
    fn glyphs_fill_a_shelf_then_start_the_next_below_the_tallest() {
        let mut a = Atlas::new(20);
        let gs = [glyph(8, 4), glyph(8, 9), glyph(8, 3)];
        let at: Vec<_> = gs
            .iter()
            .map(|g| match a.place(g) {
                Placed::New(s) => (s.x, s.y),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(at, [(0, 0), (8, 0), (0, 9)]);
    }

    #[test]
    fn a_full_atlas_says_so_and_reset_makes_room() {
        let mut a = Atlas::new(16);
        let (first, second) = (glyph(16, 16), glyph(16, 16));
        assert!(matches!(a.place(&first), Placed::New(_)));
        assert_eq!(a.place(&second), Placed::Full);
        a.reset();
        assert!(matches!(a.place(&second), Placed::New(_)));
    }

    #[test]
    fn a_glyph_bigger_than_the_atlas_never_fits() {
        let mut a = Atlas::new(16);
        assert_eq!(a.place(&glyph(17, 4)), Placed::Full);
        a.reset();
        assert_eq!(a.place(&glyph(4, 17)), Placed::Full);
    }
}
