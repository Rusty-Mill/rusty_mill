//! A scene turned into instance data: pure, so it is tested without a GPU.

use std::rc::Rc;
use std::sync::Arc;

use rusty_render::glyph::Glyph;
use rusty_render::{Item, Scene, UiText};

use crate::atlas::{Atlas, Placed, Slot};

/// Bytes in one instance: three `vec4<f32>`.
pub(crate) const STRIDE: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Fills and borders: both are a rounded box by distance.
    Quad,
    Glyph,
    /// An index into [`Batch::images`].
    Image(usize),
    /// A glass surface: needs the backdrop pass.
    Glass,
}

/// Instances `start..end` are drawn by the pipeline for `kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub kind: Kind,
    /// Scissor box `[x, y, w, h]` in px, or `None` for the whole target.
    pub clip: Option<[u32; 4]>,
    pub start: u32,
    pub end: u32,
}

pub(crate) struct Image {
    pub width: usize,
    pub pixels: Arc<[u32]>,
}

#[derive(Default)]
pub(crate) struct Batch {
    pub bytes: Vec<u8>,
    pub runs: Vec<Run>,
    pub images: Vec<Image>,
    /// Whether any run is [`Kind::Glass`].
    pub has_glass: bool,
    /// The clip in force for the instances pushed next.
    clip: Option<[u32; 4]>,
    /// Glyph bitmaps the atlas has not got yet.
    pub uploads: Vec<(Slot, Rc<Glyph>)>,
}

pub(crate) use rusty_render::{GLASS_REACH as REACH, MAX_REFRACTION};

impl Batch {
    /// Whether what a panel at `rect` samples (its box and `REACH` around it)
    /// reaches an instance already in `run`.
    fn overlaps(&self, run: &Run, rect: [f32; 4]) -> bool {
        (run.start..run.end).any(|n| {
            let at = n as usize * STRIDE;
            let f = |k: usize| {
                let b = &self.bytes[at + 4 * k..at + 4 * k + 4];
                f32::from_ne_bytes([b[0], b[1], b[2], b[3]])
            };
            f(0) < rect[0] + rect[2] + REACH
                && rect[0] - REACH < f(0) + f(2)
                && f(1) < rect[1] + rect[3] + REACH
                && rect[1] - REACH < f(1) + f(3)
        })
    }

    fn push(&mut self, kind: Kind, rect: [f32; 4], a: [f32; 4], b: [f32; 4]) {
        // Glass reads what is behind it, so a panel over another starts a new
        // run: its backdrop is captured after the first is drawn.
        let split = kind == Kind::Glass && self.runs.last().is_some_and(|r| self.overlaps(r, rect));
        for v in rect.into_iter().chain(a).chain(b) {
            self.bytes.extend_from_slice(&v.to_ne_bytes());
        }
        let n = (self.bytes.len() / STRIDE) as u32;
        match self.runs.last_mut() {
            Some(run) if run.kind == kind && run.clip == self.clip && !split => run.end = n,
            _ => self.runs.push(Run {
                kind,
                clip: self.clip,
                start: n - 1,
                end: n,
            }),
        }
    }

    fn image(&mut self, width: usize, pixels: &Arc<[u32]>) -> usize {
        let same = |i: &Image| i.width == width && Arc::ptr_eq(&i.pixels, pixels);
        self.images.iter().position(same).unwrap_or_else(|| {
            self.images.push(Image {
                width,
                pixels: Arc::clone(pixels),
            });
            self.images.len() - 1
        })
    }
}

fn rgb(c: u32) -> [f32; 4] {
    rgba(c, 1.0)
}

/// `c` with `alpha`, the share of what is under it that `c` covers.
fn rgba(c: u32, alpha: f32) -> [f32; 4] {
    let ch = |s: u32| ((c >> s) & 0xff) as f32 / 255.0;
    [ch(16), ch(8), ch(0), alpha]
}

/// The CPU painter's rim strength on the translucent fallback.
const RIM_OPACITY: f32 = 0.6;

/// `scene`'s instances in paint order, or `None` when the atlas ran out of
/// room (the caller resets it and tries once more).
#[cfg(test)]
pub(crate) fn build(scene: &Scene, text: &mut UiText, atlas: &mut Atlas) -> Option<Batch> {
    build_with(scene, text, atlas, false, TEST_EXTENT)
}

/// The target size the tests build for.
#[cfg(test)]
const TEST_EXTENT: (u32, u32) = (16384, 16384);

/// As [`build`]; with `glass`, [`Item::Glass`] becomes a [`Kind::Glass`]
/// instance for the backdrop pass, otherwise the CPU painter's translucent
/// fallback (two quads). `extent` is the target's width and height in
/// pixels: a stroke or fill is only walked inside it and the active clip, so
/// its cost follows what can be seen, not how far its points reach.
pub(crate) fn build_with(
    scene: &Scene,
    text: &mut UiText,
    atlas: &mut Atlas,
    glass: bool,
    extent: (u32, u32),
) -> Option<Batch> {
    let mut out = Batch::default();
    for item in &scene.items {
        match item {
            Item::Clip(rect) => {
                out.clip = rect.map(|r| r.pixel_box());
            }
            Item::Quad {
                rect,
                radius,
                color,
            } => out.push(
                Kind::Quad,
                [rect.x, rect.y, rect.w, rect.h],
                [*radius, 0.0, 0.0, 0.0],
                rgb(*color),
            ),
            Item::Border {
                rect,
                radius,
                width,
                color,
            } => out.push(
                Kind::Quad,
                [rect.x, rect.y, rect.w, rect.h],
                [*radius, *width, 1.0, 0.0],
                rgb(*color),
            ),
            Item::Glass {
                rect,
                radius,
                material,
            } => {
                let r = [rect.x, rect.y, rect.w, rect.h];
                if glass {
                    // a = (radius, refraction px, blur px, opacity); b = tint
                    // and rim as exact integers (0xRRGGBB fits an f32).
                    out.has_glass = true;
                    out.push(
                        Kind::Glass,
                        r,
                        [
                            *radius,
                            material.refraction.clamp(0.0, MAX_REFRACTION),
                            material.blur,
                            material.opacity.clamp(0.0, 1.0),
                        ],
                        [material.tint as f32, material.rim as f32, 0.0, 0.0],
                    );
                    continue;
                }
                out.push(
                    Kind::Quad,
                    r,
                    [*radius, 0.0, 0.0, 0.0],
                    rgba(material.tint, material.opacity.clamp(0.0, 1.0)),
                );
                out.push(
                    Kind::Quad,
                    r,
                    [*radius, 1.0, 1.0, 0.0],
                    rgba(material.rim, RIM_OPACITY),
                );
            }
            Item::Text(t) => {
                // The CPU painter's placement: whole-pixel pen and baseline.
                let (ox, oy) = (t.x.round() as i32, t.baseline.round() as i32);
                for placed in text.layout(&t.text, t.weight, t.px) {
                    let g = &placed.glyph;
                    if g.width == 0 || g.height == 0 {
                        continue;
                    }
                    let slot = match atlas.place(g) {
                        Placed::Old(slot) => slot,
                        Placed::New(slot) => {
                            out.uploads.push((slot, Rc::clone(g)));
                            slot
                        }
                        Placed::Full => return None,
                    };
                    let (x, y) = (ox + placed.x + g.left, oy + g.top);
                    out.push(
                        Kind::Glyph,
                        [x as f32, y as f32, g.width as f32, g.height as f32],
                        [slot.x as f32, slot.y as f32, 0.0, 0.0],
                        rgb(t.color),
                    );
                }
            }
            Item::Stroke {
                lines,
                width,
                color,
            } => {
                // One 1-px quad per covered pixel, at the coverage the CPU
                // painter uses: the same pixels with no new shader.
                let b = rusty_render::vector::bounds(lines, *width);
                let (x0, y0, x1, y1) = walk_box(&b, extent, out.clip);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let a = rusty_render::vector::coverage(
                            lines,
                            *width,
                            (x as f32 + 0.5, y as f32 + 0.5),
                        );
                        if a > 0.0 {
                            out.push(
                                Kind::Quad,
                                [x as f32, y as f32, 1.0, 1.0],
                                [0.0; 4],
                                rgba(*color, a),
                            );
                        }
                    }
                }
            }
            Item::Fill { lines, color } => {
                // The CPU painter's coverage per pixel; a row's fully covered
                // pixels merge into one quad, so a big fill costs its edges.
                let b = rusty_render::vector::bounds(lines, 0.0);
                let (x0, y0, x1, y1) = walk_box(&b, extent, out.clip);
                let closed = rusty_render::vector::close(lines);
                for y in y0..y1 {
                    let mut run: Option<i64> = None;
                    for x in x0..=x1 {
                        let a = if x < x1 {
                            rusty_render::vector::fill_coverage(
                                &closed,
                                (x as f32 + 0.5, y as f32 + 0.5),
                            )
                        } else {
                            0.0
                        };
                        match (run, a >= 1.0) {
                            (None, true) => run = Some(x),
                            (Some(start), false) => {
                                out.push(
                                    Kind::Quad,
                                    [start as f32, y as f32, (x - start) as f32, 1.0],
                                    [0.0; 4],
                                    rgba(*color, 1.0),
                                );
                                run = None;
                            }
                            _ => {}
                        }
                        if a > 0.0 && a < 1.0 {
                            out.push(
                                Kind::Quad,
                                [x as f32, y as f32, 1.0, 1.0],
                                [0.0; 4],
                                rgba(*color, a),
                            );
                        }
                    }
                }
            }
            Item::Image {
                rect,
                width,
                pixels,
            } => {
                if *width == 0 {
                    continue;
                }
                // The CPU blit: unscaled, clipped to the rect and the bitmap.
                let w = (rect.w as usize).min(*width);
                let h = (rect.h as usize).min(pixels.len() / width);
                if w == 0 || h == 0 {
                    continue;
                }
                let kind = Kind::Image(out.image(*width, pixels));
                out.push(
                    kind,
                    [rect.x.round(), rect.y.round(), w as f32, h as f32],
                    [0.0; 4],
                    [0.0; 4],
                );
            }
        }
    }
    Some(out)
}

/// The pixels `b` can touch, inside the target (`extent` px wide and tall) and the
/// active clip, as `(x0, y0, x1, y1)`: a walk costs what is shown.
fn walk_box(
    b: &rusty_render::Rect,
    extent: (u32, u32),
    clip: Option<[u32; 4]>,
) -> (i64, i64, i64, i64) {
    let (mut x0, mut y0) = (b.x.floor().max(0.0) as i64, b.y.floor().max(0.0) as i64);
    let (mut x1, mut y1) = (
        ((b.x + b.w).ceil() as i64).min(i64::from(extent.0)),
        ((b.y + b.h).ceil() as i64).min(i64::from(extent.1)),
    );
    if let Some([cx, cy, cw, ch]) = clip {
        x0 = x0.max(i64::from(cx));
        y0 = y0.max(i64::from(cy));
        x1 = x1.min(i64::from(cx) + i64::from(cw));
        y1 = y1.min(i64::from(cy) + i64::from(ch));
    }
    (x0, y0, x1, y1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Rect, TextRun, Weight};

    /// A stroke far bigger than its clip costs what the clip shows: the
    /// instances stay inside the clip box however far the points reach.
    #[test]
    fn a_huge_stroke_under_a_small_clip_stays_inside_the_clip() {
        let scene = Scene {
            items: vec![
                Item::Clip(Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0,
                })),
                Item::Stroke {
                    lines: Arc::new(vec![vec![(0.0, 0.0), (100_000.0, 100_000.0)]]),
                    width: 2.0,
                    color: 0x00FF00,
                },
            ],
        };
        let mut ui = UiText::embedded().expect("fonts");
        let b = build(&scene, &mut ui, &mut Atlas::new(64)).expect("fits");
        let n = b.bytes.len() / STRIDE;
        assert!(n > 0 && n <= 100, "{n} instances");
    }

    #[test]
    fn a_stroke_becomes_one_pixel_quads_with_coverage() {
        let scene = Scene {
            items: vec![Item::Stroke {
                lines: Arc::new(vec![vec![(2.0, 5.5), (8.0, 5.5)]]),
                width: 1.0,
                color: 0x00FF00,
            }],
        };
        let mut ui = UiText::embedded().expect("fonts");
        let mut atlas = Atlas::new(64);
        let b = build(&scene, &mut ui, &mut atlas).expect("fits");
        assert!(b.bytes.len() / STRIDE > 6);
        assert_eq!(b.runs.len(), 1);
        assert_eq!(b.runs[0].kind, Kind::Quad);
    }

    fn square_fill(side: f32) -> Item {
        Item::Fill {
            lines: Arc::new(vec![vec![
                (1.0, 1.0),
                (1.0 + side, 1.0),
                (1.0 + side, 1.0 + side),
                (1.0, 1.0 + side),
            ]]),
            color: 0x00FF00,
        }
    }

    /// A fill's covered rows merge into runs: a 60x40 box costs about a quad
    /// per row, not one per pixel.
    #[test]
    fn a_fill_merges_full_pixels_into_row_runs() {
        let mut ui = UiText::embedded().expect("fonts");
        let scene = Scene {
            items: vec![Item::Fill {
                lines: Arc::new(vec![vec![
                    (2.0, 2.0),
                    (62.0, 2.0),
                    (62.0, 42.0),
                    (2.0, 42.0),
                ]]),
                color: 0x00FF00,
            }],
        };
        let b = build(&scene, &mut ui, &mut Atlas::new(64)).expect("fits");
        let n = b.bytes.len() / STRIDE;
        assert!((40..=120).contains(&n), "{n} instances for 40 rows");
    }

    /// Without a clip, the walk stops at the actual target, not the device
    /// limit: a 100,000 px square into a 100x64 target costs its 64 rows.
    #[test]
    fn a_huge_fill_without_a_clip_is_walked_only_inside_the_target() {
        let mut ui = UiText::embedded().expect("fonts");
        let scene = Scene {
            items: vec![square_fill(100_000.0)],
        };
        let b = build_with(&scene, &mut ui, &mut Atlas::new(64), false, (100, 64)).expect("fits");
        let n = b.bytes.len() / STRIDE;
        assert!((1..=200).contains(&n), "{n} instances");
        let stroke = Scene {
            items: vec![Item::Stroke {
                lines: Arc::new(vec![vec![(0.0, 0.0), (100_000.0, 100_000.0)]]),
                width: 2.0,
                color: 0x00FF00,
            }],
        };
        let b = build_with(&stroke, &mut ui, &mut Atlas::new(64), false, (100, 64)).expect("fits");
        assert!(
            b.bytes.len() / STRIDE <= 400,
            "stroke walk bounded by the target"
        );
    }

    /// A fill far bigger than its clip costs what the clip shows.
    #[test]
    fn a_huge_fill_under_a_small_clip_stays_inside_the_clip() {
        let mut ui = UiText::embedded().expect("fonts");
        let scene = Scene {
            items: vec![
                Item::Clip(Some(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0,
                })),
                square_fill(100_000.0),
            ],
        };
        let b = build(&scene, &mut ui, &mut Atlas::new(64)).expect("fits");
        let n = b.bytes.len() / STRIDE;
        assert!(n > 0 && n <= 100, "{n} instances");
    }

    fn quad(x: f32) -> Item {
        Item::Quad {
            rect: Rect {
                x,
                y: 0.0,
                w: 4.0,
                h: 4.0,
            },
            radius: 0.0,
            color: 0xFF8000,
        }
    }

    fn text(s: &str) -> Item {
        Item::Text(TextRun {
            x: 2.0,
            baseline: 12.0,
            text: s.into(),
            weight: Weight::Regular,
            px: 13.0,
            color: 0xFFFFFF,
        })
    }

    fn run(items: Vec<Item>) -> Batch {
        let mut ui = UiText::embedded().expect("fonts");
        build(&Scene { items }, &mut ui, &mut Atlas::new(512)).expect("fits")
    }

    #[test]
    fn neighbours_of_one_kind_share_a_run_and_order_is_kept() {
        let img: Arc<[u32]> = vec![1; 8].into();
        let b = run(vec![
            quad(0.0),
            quad(5.0),
            text("hi"),
            Item::Image {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 4.0,
                    h: 2.0,
                },
                width: 4,
                pixels: img,
            },
            quad(9.0),
        ]);
        let kinds: Vec<_> = b.runs.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [Kind::Quad, Kind::Glyph, Kind::Image(0), Kind::Quad]);
        assert_eq!(
            b.runs[0],
            Run {
                kind: Kind::Quad,
                clip: None,
                start: 0,
                end: 2
            }
        );
        assert_eq!(b.bytes.len() / STRIDE, b.runs.last().unwrap().end as usize);
    }

    #[test]
    fn a_clip_splits_runs_and_tags_those_inside_it() {
        let clip = Item::Clip(Some(Rect {
            x: 1.5,
            y: 2.0,
            w: 8.0,
            h: 3.2,
        }));
        let b = run(vec![
            quad(0.0),
            clip,
            quad(1.0),
            quad(2.0),
            Item::Clip(None),
            quad(3.0),
        ]);
        let seen: Vec<_> = b.runs.iter().map(|r| (r.clip, r.end - r.start)).collect();
        // The box grows to whole pixels: floor the origin, ceil the far edge.
        assert_eq!(seen, [(None, 1), (Some([1, 2, 9, 4]), 2), (None, 1)]);
    }

    /// The GPU scissor and the CPU clip cover the same solid pixels, for
    /// fractional and nested clip boxes.
    #[test]
    fn the_scissor_matches_the_cpu_clip_pixel_for_pixel() {
        use rusty_render::Pixmap;
        let r = |x, y, w, h| Rect { x, y, w, h };
        let cases = [
            r(1.5, 2.25, 8.0, 3.2),
            r(0.4, 0.6, 5.5, 5.5),
            r(3.0, 3.0, 4.0, 4.0),
            r(1.5, 2.5, 0.0, 0.0),
            r(1.5, 2.5, 6.0, 0.0),
            // A nested clip arrives as the intersection of its parents.
            r(1.5, 2.25, 8.0, 3.2)
                .intersect(&r(4.7, 0.0, 9.0, 9.0))
                .unwrap(),
        ];
        for clip in cases {
            let scene = Scene {
                items: vec![
                    Item::Clip(Some(clip)),
                    quad_over(r(0.0, 0.0, 16.0, 12.0)),
                    Item::Clip(None),
                ],
            };
            let mut cpu = Pixmap::new(16, 12, 0);
            scene.paint(&mut cpu, &mut UiText::embedded().expect("fonts"));
            let b = run(scene.items);
            let [sx, sy, sw, sh] = b.runs[0].clip.expect("clipped");
            for y in 0..12u32 {
                for x in 0..16u32 {
                    let inside = x >= sx && x < sx + sw && y >= sy && y < sy + sh;
                    let drawn = cpu.pixels()[(y * 16 + x) as usize] == 0xFF8000;
                    assert_eq!(inside, drawn, "{clip:?} at ({x},{y})");
                }
            }
        }
    }

    fn quad_over(rect: Rect) -> Item {
        Item::Quad {
            rect,
            radius: 0.0,
            color: 0xFF8000,
        }
    }

    #[test]
    fn a_colour_is_three_unit_floats() {
        let b = run(vec![quad(0.0)]);
        let f = |i: usize| f32::from_ne_bytes(b.bytes[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(
            [f(8), f(9), f(10)],
            [1.0, 128.0 / 255.0, 0.0].map(|v: f32| v)
        );
    }

    #[test]
    fn each_distinct_glyph_is_uploaded_once() {
        let b = run(vec![text("aa"), text("a")]);
        assert_eq!(b.bytes.len() / STRIDE, 3, "three glyph instances");
        assert_eq!(b.uploads.len(), 1, "one bitmap");
    }

    #[test]
    fn spaces_draw_nothing() {
        assert!(run(vec![text("   ")]).runs.is_empty());
    }

    #[test]
    fn the_same_image_twice_is_one_texture() {
        let img: Arc<[u32]> = vec![1; 4].into();
        let at = |x| Item::Image {
            rect: Rect {
                x,
                y: 0.0,
                w: 2.0,
                h: 2.0,
            },
            width: 2,
            pixels: Arc::clone(&img),
        };
        let b = run(vec![at(0.0), at(5.0)]);
        assert_eq!(b.images.len(), 1);
        assert_eq!(b.runs.len(), 1);
    }

    #[test]
    fn one_bitmap_at_two_widths_is_two_textures() {
        let img: Arc<[u32]> = vec![1; 6].into();
        let at = |x, width| Item::Image {
            rect: Rect {
                x,
                y: 0.0,
                w: 3.0,
                h: 2.0,
            },
            width,
            pixels: Arc::clone(&img),
        };
        assert_eq!(run(vec![at(0.0, 3), at(5.0, 2)]).images.len(), 2);
    }

    #[test]
    fn an_image_is_clipped_to_its_bitmap_and_an_empty_one_is_skipped() {
        let img: Arc<[u32]> = vec![1; 6].into(); // 3 wide, 2 high
        let big = Item::Image {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 99.0,
                h: 99.0,
            },
            width: 3,
            pixels: Arc::clone(&img),
        };
        let none = Item::Image {
            rect: Rect {
                x: 0.0,
                y: 0.0,
                w: 9.0,
                h: 9.0,
            },
            width: 0,
            pixels: img,
        };
        let b = run(vec![big, none]);
        let f = |i: usize| f32::from_ne_bytes(b.bytes[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(b.bytes.len() / STRIDE, 1);
        assert_eq!([f(2), f(3)], [3.0, 2.0]);
    }

    #[test]
    fn a_full_atlas_stops_the_build() {
        let mut ui = UiText::embedded().expect("fonts");
        let scene = Scene {
            items: vec![text("abc")],
        };
        assert!(build(&scene, &mut ui, &mut Atlas::new(4)).is_none());
    }
}
