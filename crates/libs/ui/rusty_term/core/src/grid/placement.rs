//! Headless Kitty image placements.
//!
//! The windowed front-end overlays pixel images ([`super::GridImage`]) on the
//! cells they cover, but only with the `gui` feature, and the overlay is not
//! part of a checkpoint. A mux server's grid has neither. A [`Placement`] is
//! the small always-on record of the same fact for images that live in the
//! Kitty store: stored image `image` covers `cols` x `rows` cells whose top
//! row is anchored at `serial` (see [`super::Grid`]'s `total_scrolled`), so it
//! scrolls with its text. Pixels stay in the store; a placement holds none.
//!
//! Sixel, iTerm2 and store-less Kitty images keep only their half-block
//! cells here, exactly as before.

use super::Grid;
use crate::checkpoint::{Error, Result, Writer, fields};

/// The most placements a grid keeps; the oldest is dropped first.
pub const MAX_PLACEMENTS: usize = 64;

/// The most stubs a checkpoint may carry: the store holds at most 16 images.
const MAX_STUBS: usize = 16;

/// A stored Kitty image placed on the grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Id of the image in the Kitty store.
    pub image: u32,
    /// Stable scroll position of the top cell row.
    pub serial: usize,
    /// Leftmost cell column.
    pub col: usize,
    /// Footprint in cells.
    pub cols: usize,
    pub rows: usize,
}

/// A stored image known by shape only: what a pixel-free checkpoint carries
/// in place of the store (C53 S2b, D463). The client fetches its pixels and
/// hands them to [`Grid::fill_image`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageStub {
    pub id: u32,
    pub w: usize,
    pub h: usize,
    /// Frames the full image has; a fetch yields the current one only.
    pub frames: usize,
}
fields!(ImageStub, [id, w, h, frames]);

/// The most pixels one image may claim, the store's own cap.
const STUB_PIXELS_MAX: usize = 16 * 1024 * 1024;

/// A placement as checkpointed: `top` is the top row relative to the live
/// screen's first row.
struct WirePlacement {
    image: u32,
    top: i32,
    col: usize,
    cols: usize,
    rows: usize,
}
fields!(WirePlacement, [image, top, col, cols, rows]);

/// Where `render_image_sized` put an image: the cells it covers.
pub(crate) struct Footprint {
    pub serial: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    /// The images placed on the grid, oldest first.
    pub fn placements(&self) -> &[Placement] {
        &self.placements
    }

    /// `(grid id, stamp)` of the last change to a stored image or placement:
    /// equal across two looks only if neither changed between them, so a
    /// mux delta can skip images that did not move.
    pub fn image_stamp(&self) -> (u64, u64) {
        (self.id, self.image_stamp)
    }

    /// The viewport row of `p`'s top cell: negative when scrolled partly
    /// above the view, as [`Grid::image_top_row`].
    pub fn placement_top_row(&self, p: &Placement) -> isize {
        let off = self.view_offset.min(self.scrollback.len());
        p.serial as isize - self.total_scrolled as isize + off as isize
    }

    pub(super) fn touch_images(&mut self) {
        self.stamp += 1;
        self.image_stamp = self.stamp;
    }

    /// Record that stored image `image` now covers `cols` x `rows` cells from
    /// `(col, serial)`. Ignored if the image is not in the store.
    pub(crate) fn place_image(
        &mut self,
        image: u32,
        serial: usize,
        col: usize,
        cols: usize,
        rows: usize,
    ) {
        if !self.knows_image(image) || cols == 0 || rows == 0 {
            return;
        }
        if self.placements.len() >= MAX_PLACEMENTS {
            self.placements.remove(0);
        }
        self.placements.push(Placement {
            image,
            serial,
            col,
            cols,
            rows,
        });
        self.touch_images();
    }

    /// Drop placements whose image left the store, or whose rows left the
    /// retained scrollback; stamp if any went.
    pub(super) fn prune_placements(&mut self) {
        let oldest = self.total_scrolled.saturating_sub(self.scrollback.len());
        let before = self.placements.len();
        let (store, stubs) = (&self.kitty_images, &self.image_stubs);
        self.placements.retain(|p| {
            p.serial + p.rows > oldest
                && (store.iter().any(|i| i.id == p.image) || stubs.iter().any(|i| i.id == p.image))
        });
        if self.placements.len() != before {
            self.touch_images();
        }
    }

    /// Drop every placement (clear, resize, alternate screen, reset).
    pub(super) fn clear_placements(&mut self) {
        if !self.placements.is_empty() {
            self.placements.clear();
            self.touch_images();
        }
    }

    /// Drop placements whose rows overlap screen rows `top..=bottom`, for a
    /// scroll that moves cells without advancing the scroll count (a scroll
    /// region, the alternate screen, insert/delete lines). Their footprint
    /// can no longer be tracked, so they go rather than go stale.
    pub(super) fn drop_placements_over(&mut self, top: usize, bottom: usize) {
        if self.placements.is_empty() {
            return;
        }
        let base = self.total_scrolled as isize;
        let before = self.placements.len();
        self.placements.retain(|p| {
            let first = p.serial as isize - base;
            let last = first + p.rows as isize - 1;
            last < top as isize || first > bottom as isize
        });
        if self.placements.len() != before {
            self.touch_images();
        }
    }

    /// The optional trailing checkpoint section: written only when there are
    /// placements, so a checkpoint without any is byte-identical to one from
    /// before placements existed and still decodes. Rows are written relative
    /// to the live screen's top (negative = in scrollback), because the
    /// absolute `total_scrolled` count is not carried.
    pub(crate) fn write_placements(&self, w: &mut Writer) -> Result<()> {
        if self.placements.is_empty() {
            return Ok(());
        }
        let wire = self
            .placements
            .iter()
            .map(|p| {
                Ok(WirePlacement {
                    image: p.image,
                    top: i32::try_from(p.serial as i64 - self.total_scrolled as i64)
                        .map_err(|_| Error("placement row"))?,
                    col: p.col,
                    cols: p.cols,
                    rows: p.rows,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        crate::checkpoint::Wire::write(&wire, w)
    }

    /// Read the trailing section into a freshly decoded grid. Anchors the
    /// grid's scroll count at its retained history, or deeper if a placement
    /// reaches above it. Validation then drops nothing that still shows.
    pub(crate) fn read_placements(&mut self, r: &mut crate::checkpoint::Reader<'_>) -> Result<()> {
        // The count is checked before anything is allocated for the list.
        let n: usize = crate::checkpoint::Wire::read(r)?;
        if n > MAX_PLACEMENTS {
            return Err(Error("placement count"));
        }
        let mut wire = Vec::with_capacity(n);
        for _ in 0..n {
            wire.push(<WirePlacement as crate::checkpoint::Wire>::read(r)?);
        }
        // Anchor so every serial is non-negative: a placement whose top rows
        // were evicted (scrollback capped below its height) has a top above
        // the retained history yet still shows on screen.
        let deepest = wire.iter().map(|p| -i64::from(p.top)).max().unwrap_or(0);
        self.total_scrolled = self
            .scrollback
            .len()
            .max(usize::try_from(deepest).unwrap_or(0));
        let base = self.total_scrolled as i64;
        self.placements = wire
            .into_iter()
            .filter_map(|p| {
                Some(Placement {
                    image: p.image,
                    serial: usize::try_from(base + i64::from(p.top)).ok()?,
                    col: p.col,
                    cols: p.cols,
                    rows: p.rows,
                })
            })
            .collect();
        self.touch_images();
        Ok(())
    }

    /// Whether `id` is in the store or known by shape.
    fn knows_image(&self, id: u32) -> bool {
        self.kitty_images.iter().any(|i| i.id == id) || self.image_stubs.iter().any(|i| i.id == id)
    }

    /// Images known by shape whose pixels have not arrived.
    pub fn image_stubs(&self) -> &[ImageStub] {
        &self.image_stubs
    }

    /// The shape of every image in the store, oldest first: what a server
    /// tells a pixel-free client about its store.
    pub fn image_shapes(&self) -> Vec<ImageStub> {
        self.kitty_images
            .iter()
            .map(|i| ImageStub {
                id: i.id,
                w: i.w,
                h: i.h,
                frames: i.frames.len(),
            })
            .collect()
    }

    /// Bytes the stored images hold, at 4 a pixel and every animation frame
    /// counted: what a server-wide image budget adds up (D395).
    pub fn image_bytes(&self) -> usize {
        self.kitty_images
            .iter()
            .map(|i| i.w * i.h * i.frames.len() * 4)
            .sum()
    }

    /// Drop the oldest stored image, with its placements. Returns whether
    /// there was one.
    pub fn drop_oldest_image(&mut self) -> bool {
        if self.kitty_images.is_empty() {
            return false;
        }
        let id = self.kitty_images.remove(0).id;
        self.kitty_virtual.retain(|(i, _, _)| *i != id);
        self.touch_images();
        self.prune_placements();
        #[cfg(any(test, feature = "gui"))]
        self.rebuild_overlays();
        true
    }

    /// Honour private stub declarations (`a=s`, see [`crate::kitty_lazy`]).
    /// Off by default, so a program cannot declare images in its own terminal.
    pub fn set_accepts_stubs(&mut self, on: bool) {
        self.accepts_stubs = on;
    }

    /// `(w, h)` of the stub `id`, if it is one.
    pub(crate) fn stub_shape(&self, id: u32) -> Option<(usize, usize)> {
        let s = self.image_stubs.iter().find(|s| s.id == id)?;
        Some((s.w, s.h))
    }

    /// The stubs the viewport shows, by id: those with a placement on a
    /// viewport row or a placeholder cell in view. Only these are fetched
    /// (D463: per visible placement); one scrolled out of view waits.
    #[cfg(any(test, feature = "gui"))]
    pub fn visible_stubs(&self) -> Vec<u32> {
        if self.image_stubs.is_empty() {
            return Vec::new();
        }
        let rows = self.rows as isize;
        let mut ids: Vec<u32> = self
            .placements
            .iter()
            .filter(|p| {
                let top = self.placement_top_row(p);
                top < rows && top + p.rows as isize > 0
            })
            .map(|p| p.image)
            .collect();
        if let Some(cells) = self.placeholder_map() {
            ids.extend(cells.iter().flatten().map(|&(id, _, _)| id));
        }
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| self.image_stubs.iter().any(|s| s.id == *id));
        ids
    }

    /// Give up on stub `id`, whose pixels could not be fetched: its
    /// placements go with it and nothing is drawn (gui-design D116). A later
    /// declaration of the id makes a new stub. Returns whether it was one.
    pub fn drop_stub(&mut self, id: u32) -> bool {
        let before = self.image_stubs.len();
        self.image_stubs.retain(|s| s.id != id);
        let dropped = self.image_stubs.len() != before;
        if dropped {
            self.touch_images();
            self.prune_placements();
        }
        dropped
    }

    /// Learn from the server that image `id` now exists with this shape (a
    /// private `a=s` command). The server keeps its own caps and sends a
    /// delete for every image it evicts, so nothing is evicted here: a
    /// declaration over the store's caps is refused instead. Placements of
    /// `id` stay; any pixels held for an earlier `id` go. Returns whether
    /// the declaration was taken.
    pub(crate) fn declare_image_stub(&mut self, stub: ImageStub) -> bool {
        let ImageStub { id, w, h, frames } = stub;
        let bad = !self.accepts_stubs
            || id == 0
            || frames == 0
            || w == 0
            || h == 0
            || w.checked_mul(h)
                .and_then(|n| n.checked_mul(frames))
                .is_none_or(|n| n > STUB_PIXELS_MAX);
        if bad {
            return false;
        }
        #[cfg(any(test, feature = "gui"))]
        let had_pixels = self.kitty_images.iter().any(|i| i.id == id);
        self.kitty_images.retain(|i| i.id != id);
        self.image_stubs.retain(|s| s.id != id);
        let held: usize = self
            .kitty_images
            .iter()
            .map(|i| i.w * i.h * i.frames.len())
            .sum::<usize>()
            + self
                .image_stubs
                .iter()
                .map(|s| s.w * s.h * s.frames)
                .sum::<usize>();
        let full = self.kitty_images.len() + self.image_stubs.len() >= MAX_STUBS;
        if full || held + w * h * frames > STUB_PIXELS_MAX {
            self.prune_placements();
            #[cfg(any(test, feature = "gui"))]
            if had_pixels {
                self.rebuild_overlays();
            }
            self.touch_images();
            return false;
        }
        self.image_stubs.push(stub);
        #[cfg(any(test, feature = "gui"))]
        if had_pixels {
            self.rebuild_overlays();
        }
        self.touch_images();
        true
    }

    /// Hand over the fetched pixels of stub `id` (row-major `w` x `h`, `None`
    /// transparent). Returns whether it was a stub of that shape; a wrong
    /// size or an unknown id changes nothing.
    pub fn fill_image(&mut self, id: u32, w: usize, h: usize, pixels: Vec<Option<u32>>) -> bool {
        let Some(at) = self.image_stubs.iter().position(|s| s.id == id) else {
            return false;
        };
        if (self.image_stubs[at].w, self.image_stubs[at].h) != (w, h) || pixels.len() != w * h {
            return false;
        }
        self.image_stubs.remove(at);
        self.kitty_images.push(super::KittyImage {
            id,
            w,
            h,
            frames: vec![super::KittyFrame {
                pixels: pixels.into(),
                gap_ms: 0,
            }],
            current: 0,
            playing: false,
            last_advance: None,
        });
        #[cfg(any(test, feature = "gui"))]
        self.rebuild_overlays();
        self.touch_images();
        true
    }

    /// The trailing section of a pixel-free checkpoint: the placements (even
    /// none) and then the store's shapes. Nothing when there is neither.
    pub(crate) fn write_lazy_images(&self, w: &mut Writer) -> Result<()> {
        if self.placements.is_empty() && self.kitty_images.is_empty() {
            return Ok(());
        }
        if self.placements.is_empty() {
            crate::checkpoint::Wire::write(&Vec::<WirePlacement>::new(), w)?;
        } else {
            self.write_placements(w)?;
        }
        let stubs: Vec<ImageStub> = self
            .kitty_images
            .iter()
            .map(|i| ImageStub {
                id: i.id,
                w: i.w,
                h: i.h,
                frames: i.frames.len(),
            })
            .collect();
        crate::checkpoint::Wire::write(&stubs, w)
    }

    /// Read the shapes after the placements. Hostile input is refused: more
    /// than the store holds, an empty or oversized image, or a repeated id.
    pub(crate) fn read_image_stubs(&mut self, r: &mut crate::checkpoint::Reader<'_>) -> Result<()> {
        let n: usize = crate::checkpoint::Wire::read(r)?;
        if n > MAX_STUBS {
            return Err(Error("image stub count"));
        }
        let mut stubs: Vec<ImageStub> = Vec::with_capacity(n);
        for _ in 0..n {
            let stub = <ImageStub as crate::checkpoint::Wire>::read(r)?;
            let bad = stub.frames == 0
                || stub.w == 0
                || stub.h == 0
                || stub
                    .w
                    .checked_mul(stub.h)
                    .is_none_or(|px| px > STUB_PIXELS_MAX)
                || stubs.iter().any(|s| s.id == stub.id)
                || self.kitty_images.iter().any(|i| i.id == stub.id);
            if bad {
                return Err(Error("image stub"));
            }
            stubs.push(stub);
        }
        self.image_stubs = stubs;
        self.touch_images();
        Ok(())
    }

    /// Rebuild the pixel overlays ([`super::GridImage`]) of a freshly decoded
    /// grid from its placements and store (C53 S3). A checkpoint carries
    /// both but not the overlays, so images placed before an attach would
    /// otherwise show only their half-block cells. A stored image with more
    /// than one frame animates through `anim`; one with no frame draws
    /// nothing (gui-design: an image that cannot be shown draws nothing).
    #[cfg(any(test, feature = "gui"))]
    pub(crate) fn rebuild_overlays(&mut self) {
        // Newest placements win, as live drawing drops the oldest overlay.
        let skip = self.placements.len().saturating_sub(super::MAX_OVERLAYS);
        let overlays: Vec<super::GridImage> = self
            .placements
            .iter()
            .skip(skip)
            .filter_map(|p| {
                let img = self.kitty_images.iter().find(|i| i.id == p.image)?;
                let frame = img.frames.get(img.current).or_else(|| img.frames.first())?;
                Some(super::GridImage {
                    serial: p.serial,
                    col: p.col,
                    cols: p.cols,
                    rows: p.rows,
                    pw: img.w,
                    ph: img.h,
                    pixels: frame.pixels.clone(),
                    anim: (img.frames.len() > 1).then_some(img.id),
                })
            })
            .collect();
        self.images = overlays;
    }

    /// Placements must name a stored image, stay within the cap, and have a
    /// sane footprint. Height is not capped by the current history: a tall
    /// placement made under a larger cap may be partly retained after it
    /// shrinks, and its bottom is already bounded by the screen.
    pub(crate) fn validate_placements(&self) -> Result<()> {
        let bad = self.placements.len() > MAX_PLACEMENTS
            || self.placements.iter().any(|p| {
                p.cols == 0
                    || p.rows == 0
                    || p.col >= self.cols
                    || p.col.saturating_add(p.cols) > self.cols
                    || p.serial.saturating_add(p.rows)
                        > self.total_scrolled.saturating_add(self.rows)
                    || !self.knows_image(p.image)
            });
        if bad {
            return Err(Error("placement bounds"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::WirePlacement;
    use crate::{AnsiParser, Grid, checkpoint};

    /// `a=T` of a 1x2 image with id 7 at the cursor, 4 cells wide, then `X`.
    const PLACE: &[u8] = b"\x1b_Ga=T,f=32,s=1,v=2,i=7,c=4,r=2;/wAA//8AAP8=\x1b\\X";

    fn fed(cols: usize, rows: usize, data: &[u8]) -> (Grid, AnsiParser) {
        let (mut g, mut p) = (Grid::new(cols, rows), AnsiParser::new());
        p.advance(&mut g, data);
        (g, p)
    }

    #[test]
    fn only_stubs_placed_in_view_are_wanted() {
        let mut g = Grid::new(20, 5);
        g.set_accepts_stubs(true);
        g.set_scrollback_max(100);
        let mut p = AnsiParser::new();
        p.advance(&mut g, b"\x1b_Ga=s,i=7,s=1,v=2,n=1\x1b\\");
        p.advance(&mut g, b"\x1b_Ga=s,i=8,s=1,v=2,n=1\x1b\\");
        assert!(g.visible_stubs().is_empty(), "declared, not placed");
        p.advance(&mut g, b"\x1b_Ga=p,i=7,c=2,r=1\x1b\\");
        assert_eq!(g.visible_stubs(), [7]);
        p.advance(&mut g, &b"\r\n".repeat(10));
        assert!(g.visible_stubs().is_empty(), "scrolled out of view");
        g.scroll_view_up(100);
        assert_eq!(g.visible_stubs(), [7], "scrolled back into view");
    }

    #[test]
    fn dropping_a_stub_removes_it_once() {
        let mut g = Grid::new(20, 10);
        g.set_accepts_stubs(true);
        let mut p = AnsiParser::new();
        p.advance(&mut g, b"\x1b_Ga=s,i=7,s=1,v=2,n=1\x1b\\");
        assert!(g.drop_stub(7));
        assert!(!g.drop_stub(7));
    }

    #[test]
    fn a_stored_kitty_image_leaves_a_placement() {
        let (g, _) = fed(20, 10, PLACE);
        let [p] = g.placements() else {
            panic!("one placement, got {:?}", g.placements())
        };
        assert_eq!((p.image, p.col, p.serial), (7, 0, 0));
        assert!((1..=4).contains(&p.cols) && p.rows >= 1);
    }

    #[test]
    fn images_without_an_id_leave_only_cells() {
        let (g, _) = fed(20, 10, b"\x1b_Ga=T,f=32,s=1,v=1;/wAA/w==\x1b\\");
        assert!(g.placements().is_empty());
    }

    #[test]
    fn a_decoded_checkpoint_rebuilds_the_pixel_overlay() {
        let (g, p) = fed(20, 10, PLACE);
        assert_eq!(g.images().len(), 1, "live parsing draws an overlay");
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        let [im] = back.images() else {
            panic!("one overlay, got {}", back.images().len())
        };
        let pl = &back.placements()[0];
        assert_eq!(
            (im.serial, im.col, im.cols, im.rows),
            (pl.serial, pl.col, pl.cols, pl.rows)
        );
        assert_eq!((im.pw, im.ph, im.anim), (1, 2, None));
        assert_eq!(back.image_top_row(im), back.placement_top_row(pl));
    }

    #[test]
    fn a_rebuild_keeps_only_as_many_overlays_as_live_drawing() {
        let (mut g, mut p) = fed(20, 10, b"");
        for _ in 0..12 {
            p.advance(&mut g, PLACE);
        }
        assert_eq!(g.images().len(), 8);
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        assert_eq!(back.images().len(), 8);
    }

    #[test]
    fn a_checkpoint_without_placements_decodes_with_no_overlay() {
        let (g, p) = fed(20, 10, b"plain");
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        assert!(back.images().is_empty());
    }

    fn lazy(g: &Grid, p: &AnsiParser) -> Grid {
        checkpoint::decode(&checkpoint::encode_lazy(g, p).unwrap())
            .unwrap()
            .0
    }

    /// `encode_with_images` bytes plus a hand-written stub list.
    fn with_stubs(g: &Grid, p: &AnsiParser, stubs: &[super::ImageStub]) -> Vec<u8> {
        let mut bytes = checkpoint::encode_with_images(g, p).unwrap();
        let mut w = crate::checkpoint::Writer::new(1 << 20, None);
        if g.placements().is_empty() {
            // The placements list comes first, even when empty.
            crate::checkpoint::Wire::write(&Vec::<WirePlacement>::new(), &mut w).unwrap();
        }
        crate::checkpoint::Wire::write(&stubs.to_vec(), &mut w).unwrap();
        bytes.extend_from_slice(&w.bytes);
        bytes
    }

    #[test]
    fn a_lazy_checkpoint_carries_shapes_and_placements_not_pixels() {
        let (mut g, p) = fed(20, 10, PLACE);
        g.kitty_store(9, 512, 512, vec![Some(7); 512 * 512]);
        let full = checkpoint::encode_with_images(&g, &p).unwrap();
        let small = checkpoint::encode_lazy(&g, &p).unwrap();
        assert!(
            small.len() * 50 < full.len(),
            "{} vs {}",
            small.len(),
            full.len()
        );
        let back = lazy(&g, &p);
        assert_eq!(back.placements(), g.placements());
        assert!(back.kitty_images.is_empty());
        let ids: Vec<_> = back
            .image_stubs()
            .iter()
            .map(|s| (s.id, s.w, s.h))
            .collect();
        assert_eq!(ids, [(7, 1, 2), (9, 512, 512)]);
        assert!(
            back.images().is_empty(),
            "nothing to draw until pixels arrive"
        );
    }

    #[test]
    fn filling_a_stub_draws_the_placement() {
        let (g, p) = fed(20, 10, PLACE);
        let mut back = lazy(&g, &p);
        assert!(!back.fill_image(7, 1, 3, vec![None; 3]), "wrong shape");
        assert!(!back.fill_image(8, 1, 2, vec![None; 2]), "unknown id");
        assert!(back.fill_image(7, 1, 2, vec![Some(1), Some(2)]));
        assert!(back.image_stubs().is_empty());
        assert_eq!(back.images().len(), 1);
        assert!(!back.fill_image(7, 1, 2, vec![None; 2]), "already filled");
    }

    #[test]
    fn a_lazy_placement_survives_scrolling_and_a_grid_without_images_is_plain() {
        let (g, p) = fed(20, 5, PLACE);
        let mut back = lazy(&g, &p);
        back.set_scrollback_max(8);
        let mut q = AnsiParser::new();
        q.advance(&mut back, b"\r\n\r\n\r\n");
        assert_eq!(back.placements().len(), 1, "a stub keeps its placement");
        let (plain, pp) = fed(20, 5, b"text");
        assert_eq!(
            checkpoint::encode_lazy(&plain, &pp).unwrap(),
            checkpoint::encode(&plain, &pp).unwrap()
        );
    }

    #[test]
    fn live_store_changes_retire_the_stubs_they_replace() {
        let (g, p) = fed(20, 10, PLACE);
        // Deleted: no stub, no placement, nothing left to fill.
        let mut back = lazy(&g, &p);
        let mut q = AnsiParser::new();
        q.advance(&mut back, b"\x1b_Ga=d,d=I,i=7\x1b\\");
        assert!(back.image_stubs().is_empty() && back.placements().is_empty());
        assert!(!back.fill_image(7, 1, 2, vec![None; 2]));
        // Transmitted again: the new pixels win and a late fill is refused.
        let mut back = lazy(&g, &p);
        q.advance(&mut back, b"\x1b_Ga=t,f=32,s=1,v=2,i=7;/wAA//8AAP8=\x1b\\");
        assert!(back.image_stubs().is_empty());
        assert_eq!(back.kitty_images.len(), 1);
        assert!(!back.fill_image(7, 1, 2, vec![None; 2]));
        assert_eq!(back.kitty_images.len(), 1, "no second copy");
        // Whole-store delete and reset.
        for bytes in [&b"\x1b_Ga=d,d=A\x1b\\"[..], b"\x1bc"] {
            let mut back = lazy(&g, &p);
            q.advance(&mut back, bytes);
            assert!(back.image_stubs().is_empty(), "{bytes:?}");
        }
    }

    #[test]
    fn an_attach_mid_transmission_carries_no_payload_and_the_rest_decodes_to_nothing() {
        let (mut g, mut p) = fed(20, 10, b"");
        let chunk =
            |more: u8, data: &str| format!("\x1b_Ga=T,f=24,s=2,v=1,i=5,m={more};{data}\x1b\\");
        p.advance(&mut g, chunk(1, "AAAA").as_bytes());
        let full = checkpoint::encode_with_images(&g, &p).unwrap();
        let small = checkpoint::encode_lazy(&g, &p).unwrap();
        assert!(small.len() < full.len(), "payload dropped");
        let (mut back, mut bp) = checkpoint::decode(&small).unwrap();
        bp.advance(&mut back, "\x1b_Gm=0;AAAA\x1b\\".as_bytes());
        assert!(back.kitty_images.is_empty() && back.placements().is_empty());
        // Half an APC string in flight: its rest is ignored, not parsed as a command.
        let (mut g, mut p) = fed(20, 10, b"");
        p.advance(&mut g, b"\x1b_Ga=T,f=24,s=1,v=1,i=6;AA");
        let (mut back, mut bp) =
            checkpoint::decode(&checkpoint::encode_lazy(&g, &p).unwrap()).unwrap();
        bp.advance(&mut back, b"AA\x1b\\");
        assert!(back.kitty_images.is_empty() && back.placements().is_empty());
    }

    #[test]
    fn a_payload_free_command_in_flight_survives_a_lazy_checkpoint() {
        let (mut g, mut p) = fed(20, 10, b"");
        g.kitty_store(7, 1, 1, vec![Some(1)]);
        p.advance(&mut g, b"\x1b_Ga=d,d=I,i=7");
        let (mut back, mut bp) =
            checkpoint::decode(&checkpoint::encode_lazy(&g, &p).unwrap()).unwrap();
        back.kitty_store(7, 1, 1, vec![Some(1)]);
        bp.advance(&mut back, b"\x1b\\");
        assert!(back.kitty_get(7).is_none(), "the delete ran");
    }

    #[test]
    fn a_dropped_final_chunk_still_ends_the_transmission_at_its_boundary() {
        let (mut g, mut p) = fed(20, 10, b"");
        // Completed first chunk, then attach midway through the final one.
        p.advance(&mut g, b"\x1b_Ga=T,f=24,s=2,v=1,i=5,m=1;AAAA\x1b\\");
        p.advance(&mut g, b"\x1b_Gm=0;AA");
        let (mut back, mut bp) =
            checkpoint::decode(&checkpoint::encode_lazy(&g, &p).unwrap()).unwrap();
        bp.advance(&mut back, b"AA\x1b\\");
        // The next independent command runs; it is not eaten as a continuation.
        back.kitty_store(9, 1, 1, vec![Some(1)]);
        bp.advance(&mut back, b"\x1b_Ga=d,d=I,i=9\x1b\\");
        assert!(back.kitty_get(9).is_none(), "the delete ran");
    }

    #[test]
    fn live_stores_evict_pending_stubs_first() {
        let (g, p) = fed(20, 10, b"");
        let stubs: Vec<_> = (1..=16)
            .map(|id| super::ImageStub {
                id,
                w: 1,
                h: 1,
                frames: 1,
            })
            .collect();
        let mut back = checkpoint::decode(&with_stubs(&g, &p, &stubs)).unwrap().0;
        assert_eq!(back.image_stubs.len(), 16);
        back.kitty_store(99, 1, 1, vec![Some(1)]);
        assert_eq!(back.image_stubs.len(), 15, "the oldest stub went");
        assert!(back.image_stubs.iter().all(|s| s.id != 1));
        assert!(
            !back.fill_image(1, 1, 1, vec![Some(1)]),
            "evicted: no late fill"
        );
    }

    #[test]
    fn hostile_stub_lists_are_refused() {
        use super::ImageStub as S;
        let ok = S {
            id: 7,
            w: 1,
            h: 2,
            frames: 1,
        };
        let (g, p) = fed(20, 10, b"x");
        let refused = |stubs: &[S]| checkpoint::decode(&with_stubs(&g, &p, stubs)).is_err();
        assert!(!refused(&[ok]));
        assert!(refused(&[ok, ok]), "repeated id");
        assert!(refused(&[S { frames: 0, ..ok }]));
        assert!(refused(&[S { w: 0, ..ok }]));
        assert!(
            refused(&[S {
                w: 1 << 20,
                h: 1 << 20,
                ..ok
            }]),
            "over the pixel cap"
        );
        assert!(
            refused(&[S {
                w: usize::MAX,
                h: 2,
                ..ok
            }]),
            "overflow"
        );
        let many: Vec<S> = (0..17).map(|id| S { id, ..ok }).collect();
        assert!(refused(&many), "more than the store holds");
        let (full, fp) = fed(20, 10, PLACE);
        assert!(
            checkpoint::decode(&with_stubs(&full, &fp, &[ok])).is_err(),
            "a stub for an image already in the store"
        );
    }

    #[test]
    fn the_stamp_moves_only_when_images_change() {
        let (mut g, mut p) = fed(20, 10, b"");
        let before = g.image_stamp();
        p.advance(&mut g, b"plain text\r\n");
        assert_eq!(g.image_stamp(), before);
        p.advance(&mut g, PLACE);
        assert_ne!(g.image_stamp(), before);
        let placed = g.image_stamp();
        p.advance(&mut g, b"more text");
        assert_eq!(g.image_stamp(), placed);
    }

    #[test]
    fn a_placement_scrolls_with_its_text_and_drops_with_its_rows() {
        let (mut g, mut p) = fed(20, 5, PLACE);
        g.set_scrollback_max(8);
        let top = |g: &Grid| g.placement_top_row(&g.placements()[0]);
        assert_eq!(top(&g), 0);
        p.advance(&mut g, b"\r\n\r\n\r\n\r\n\r\n");
        assert!(top(&g) < 0, "scrolled into history");
        p.advance(&mut g, "\r\n".repeat(40).as_bytes());
        assert!(g.placements().is_empty(), "rows left the scrollback");
    }

    #[test]
    fn deleting_or_evicting_the_image_drops_its_placement() {
        let (mut g, mut p) = fed(20, 10, PLACE);
        p.advance(&mut g, b"\x1b_Ga=d,d=I,i=7\x1b\\");
        assert!(g.placements().is_empty());
        let (mut g, mut p) = fed(20, 10, PLACE);
        p.advance(&mut g, b"\x1b[2J");
        assert!(g.placements().is_empty());
    }

    #[test]
    fn placements_are_bounded() {
        let (mut g, mut p) = fed(20, 10, b"");
        for _ in 0..(super::MAX_PLACEMENTS + 5) {
            p.advance(&mut g, PLACE);
        }
        assert_eq!(g.placements().len(), super::MAX_PLACEMENTS);
    }

    #[test]
    fn a_full_checkpoint_keeps_a_placement_whose_top_row_was_evicted() {
        let (mut g, mut p) = fed(20, 5, b"");
        g.set_scrollback_max(0);
        p.advance(&mut g, PLACE);
        let mut cut = false;
        for _ in 0..8 {
            p.advance(&mut g, b"\n");
            cut = g
                .placements()
                .first()
                .is_some_and(|a| g.placement_top_row(a) < 0);
            if cut || g.placements().is_empty() {
                break;
            }
        }
        assert!(cut, "a half-evicted placement stays tracked");
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        assert_eq!(back.placements().len(), 1);
        let (a, b) = (&g.placements()[0], &back.placements()[0]);
        assert_eq!(g.placement_top_row(a), back.placement_top_row(b));
    }

    #[test]
    fn a_full_checkpoint_keeps_a_tall_placement_after_the_history_cap_shrinks() {
        let (mut g, p) = fed(
            20,
            5,
            b"\x1b_Ga=T,f=32,s=1,v=2,i=7,c=6,r=6;/wAA//8AAP8=\x1b\\",
        );
        assert_eq!(g.placements().len(), 1);
        g.set_scrollback_max(0);
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        assert_eq!(back.placements().len(), g.placements().len());
    }

    #[test]
    fn a_checkpoint_with_images_carries_placements() {
        let (g, p) = fed(20, 5, PLACE);
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        assert_eq!(back.placements(), g.placements());
        let (mut g, mut p) = fed(20, 5, PLACE);
        p.advance(&mut g, b"\r\n\r\n\r\n\r\n\r\n\r\n");
        let bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        let (back, _) = checkpoint::decode(&bytes).unwrap();
        let (a, b) = (&g.placements()[0], &back.placements()[0]);
        assert_eq!(g.placement_top_row(a), back.placement_top_row(b));
        let (g, p) = fed(20, 5, b"hi");
        let plain = checkpoint::encode_with_images(&g, &p).unwrap();
        assert_eq!(plain, checkpoint::encode(&g, &p).unwrap());
    }

    /// A v6 reader without the trailing section rejects bytes after the
    /// parser, so the default encoders must write none: the checkpoint of a
    /// grid with a placement is byte-identical to one of the same grid
    /// without it, and the half-block cells survive.
    #[test]
    fn the_default_encoders_stay_readable_by_older_v6_readers() {
        let (mut g, p) = fed(20, 5, PLACE);
        assert!(!g.placements().is_empty());
        let legacy = checkpoint::encode(&g, &p).unwrap();
        let split = checkpoint::encode_split(&g, &p, 1 << 20).unwrap().0;
        assert_ne!(legacy, checkpoint::encode_with_images(&g, &p).unwrap());
        g.placements.clear();
        assert_eq!(legacy, checkpoint::encode(&g, &p).unwrap());
        assert_eq!(split, checkpoint::encode_split(&g, &p, 1 << 20).unwrap().0);
        let (back, _) = checkpoint::decode(&legacy).unwrap();
        assert!(back.placements().is_empty());
    }

    #[test]
    fn a_hostile_trailing_section_is_rejected() {
        let (g, p) = fed(20, 5, PLACE);
        let mut bytes = checkpoint::encode_with_images(&g, &p).unwrap();
        // The last field written is the final placement's `rows`: blow it up.
        let n = bytes.len();
        bytes[n - 8..].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(checkpoint::decode(&bytes).is_err());
        // A placement whose image is not in the store.
        let mut bad = Grid::new(20, 5);
        bad.placements = g.placements().to_vec();
        assert!(bad.validate_placements().is_err());
    }

    #[test]
    fn placements_leave_when_history_is_removed_or_cells_move_untracked() {
        // History removed under a placement that already scrolled into it.
        let (mut g, mut p) = fed(20, 5, PLACE);
        p.advance(&mut g, b"\r\n\r\n\r\n\r\n\r\n\r\n\r\n");
        assert_eq!(g.placements().len(), 1);
        g.set_scrollback_max(0);
        assert!(g.placements().is_empty(), "history trimmed away");
        let (mut g, mut p) = fed(20, 5, PLACE);
        p.advance(&mut g, b"\r\n\r\n\r\n\r\n\r\n\r\n\r\n");
        p.advance(&mut g, b"\x1b[3J");
        assert!(g.placements().is_empty(), "ED 3");
        // A scroll region moves cells without history: the placement goes.
        let (mut g, mut p) = fed(20, 8, b"\x1b[1;4r");
        p.advance(&mut g, PLACE);
        assert_eq!(g.placements().len(), 1);
        p.advance(&mut g, b"\x1b[4;1H\n");
        assert!(g.placements().is_empty(), "DECSTBM scroll");
        // Insert line under it.
        let (mut g, mut p) = fed(20, 8, PLACE);
        p.advance(&mut g, b"\x1b[1;1H\x1b[L");
        assert!(g.placements().is_empty(), "IL");
        // Rows below the scrolled region are untouched.
        let (mut g, mut p) = fed(20, 8, b"\x1b[6;8r\x1b[1;1H");
        p.advance(&mut g, PLACE);
        p.advance(&mut g, b"\x1b[8;1H\n");
        assert_eq!(g.placements().len(), 1);
    }

    #[test]
    fn leaving_the_alternate_screen_drops_its_placements() {
        let (mut g, mut p) = fed(20, 5, b"\x1b[?1049h");
        p.advance(&mut g, PLACE);
        assert_eq!(g.placements().len(), 1);
        p.advance(&mut g, b"\x1b[?1049l");
        assert!(g.placements().is_empty());
    }

    #[test]
    fn every_store_mutation_moves_the_stamp() {
        let (mut g, mut p) = fed(20, 5, b"");
        let mut last = g.image_stamp();
        let mut step = |g: &Grid, what: &str| {
            let now = g.image_stamp();
            assert_ne!(now, last, "{what}");
            last = now;
        };
        p.advance(&mut g, b"\x1b_Ga=t,f=32,s=1,v=1,i=9;/wAA/w==\x1b\\");
        step(&g, "a=t");
        p.advance(&mut g, b"\x1b_Ga=f,f=32,s=1,v=1,i=9;/wAA/w==\x1b\\");
        step(&g, "a=f frame");
        p.advance(&mut g, b"\x1b_Ga=a,i=9,s=3\x1b\\");
        step(&g, "a=a");
        g.advance_animations(std::time::Instant::now());
        g.advance_animations(std::time::Instant::now() + std::time::Duration::from_secs(1));
        step(&g, "frame advance");
        p.advance(&mut g, b"\x1bc");
        step(&g, "RIS empties a transmit-only store");
    }

    #[test]
    fn an_image_that_scrolls_without_history_leaves_no_placement() {
        // Alternate screen: drawn at the bottom, the screen scrolls under it.
        let (mut g, mut p) = fed(20, 5, b"\x1b[?1049h\x1b[5;1H");
        p.advance(&mut g, PLACE);
        assert!(g.placements().is_empty(), "alt screen");
        // A scroll region: the same.
        let (mut g, mut p) = fed(20, 8, b"\x1b[1;4r\x1b[4;1H");
        p.advance(&mut g, PLACE);
        assert!(g.placements().is_empty(), "region");
        // Primary screen at the bottom scrolls into history: kept, anchored.
        let (mut g, mut p) = fed(20, 5, b"\x1b[5;1H");
        p.advance(&mut g, PLACE);
        assert_eq!(g.placements().len(), 1);
        assert!(g.placement_top_row(&g.placements()[0]) < 5);
    }

    #[test]
    fn hostile_counts_and_rects_are_rejected_on_decode() {
        let (g, p) = fed(20, 5, PLACE);
        let ok = checkpoint::encode_with_images(&g, &p).unwrap();
        // The count is the first u64 of the section; the section is the tail.
        let section = 8 + 4 + 4 + 8 * 4; // count + image + top + col, cols, rows (u64 each)
        let at = ok.len() - section;
        let mut huge = ok.clone();
        huge[at..at + 8].copy_from_slice(&(u64::MAX >> 1).to_le_bytes());
        assert!(checkpoint::decode(&huge).is_err(), "count");
        // `top` one row past the screen.
        let mut low = ok.clone();
        low[at + 12..at + 16].copy_from_slice(&5i32.to_le_bytes());
        assert!(checkpoint::decode(&low).is_err(), "top past the screen");
        // A rect hanging below the screen.
        let mut tall = ok.clone();
        tall[ok.len() - 8..].copy_from_slice(&3u64.to_le_bytes());
        tall[at + 12..at + 16].copy_from_slice(&3i32.to_le_bytes());
        assert!(checkpoint::decode(&tall).is_err(), "hangs below");
    }
}
