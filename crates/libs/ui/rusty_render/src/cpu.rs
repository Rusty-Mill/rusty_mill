//! The CPU backend: draws a [`Scene`] into a [`Pixmap`].

use crate::paint::{Pixmap, Rect};
use crate::scene::{Item, Scene};
use crate::text::UiText;

/// How much of the rim colour shows on the translucent fallback.
const RIM_OPACITY: f32 = 0.6;

impl Scene {
    /// Draw every item over what `pixmap` already holds, in order.
    pub fn paint(&self, pixmap: &mut Pixmap, text: &mut UiText) {
        for item in &self.items {
            match item {
                Item::Clip(rect) => pixmap.set_clip(*rect),
                Item::Quad {
                    rect,
                    radius,
                    color,
                } => pixmap.fill(*rect, *radius, *color),
                Item::Border {
                    rect,
                    radius,
                    width,
                    color,
                } => pixmap.border(*rect, *radius, *width, *color),
                Item::Glass {
                    rect,
                    radius,
                    material,
                } => {
                    pixmap.fill_over(*rect, *radius, material.tint, material.opacity);
                    pixmap.border_over(*rect, *radius, 1.0, material.rim, RIM_OPACITY);
                }
                Item::Text(t) => {
                    pixmap.text(text, &t.text, t.weight, t.px, t.x, t.baseline, t.color);
                }
                Item::Stroke {
                    lines,
                    width,
                    color,
                } => pixmap.stroke(lines, *width, *color),
                Item::Fill { lines, color } => pixmap.fill_path(lines, *color),
                Item::Image {
                    rect,
                    width,
                    pixels,
                } => blit(pixmap, *rect, *width, pixels),
            }
        }
        pixmap.set_clip(None);
    }
}

fn blit(pixmap: &mut Pixmap, rect: Rect, width: usize, pixels: &[u32]) {
    if width == 0 {
        return;
    }
    let (pw, ph) = (pixmap.width, pixmap.height);
    let [cx0, cy0, cx1, cy1] = pixmap.clip_box();
    let (x0, y0) = (rect.x.round() as i64, rect.y.round() as i64);
    let (w, h) = (
        (rect.w as usize).min(width),
        (rect.h as usize).min(pixels.len() / width),
    );
    let dst = pixmap.pixels_mut();
    for sy in 0..h {
        let y = y0 + sy as i64;
        if y < 0 || !(cy0..cy1.min(ph)).contains(&(y as usize)) {
            continue;
        }
        for sx in 0..w {
            let x = x0 + sx as i64;
            if x >= 0 && (cx0..cx1.min(pw)).contains(&(x as usize)) {
                dst[y as usize * pw + x as usize] = pixels[sy * width + sx];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::scene::Item;
    use crate::text::Weight;
    use crate::tree::{Node, compose};

    const BG: u32 = 0x14161A;

    fn at(p: &Pixmap, x: usize, y: usize) -> u32 {
        p.pixels()[y * p.width + x]
    }

    fn board() -> Scene {
        let ui = UiText::embedded().expect("fonts");
        let img: Arc<[u32]> = vec![0x00FF00; 16].into();
        let tree = Node::row().pad(8.0).gap(8.0).fill(0x23262D, 0.0).children([
            Node::column().width(60.0).fill(0x4F8CFF, 4.0),
            Node::text("Backlog", Weight::Medium, 13.0, 0xE6E8EC),
            Node::image(4, img),
        ]);
        compose(
            &tree,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 160.0,
                h: 40.0,
            },
            &ui,
        )
        .scene
    }

    #[test]
    fn a_clip_wholly_past_an_edge_draws_nothing_and_does_not_panic() {
        let mut ui = UiText::embedded().expect("fonts");
        let full = Rect {
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
        };
        for (x, y) in [(30.0, 0.0), (0.0, 30.0), (30.0, 30.0)] {
            let clip = Rect {
                x,
                y,
                w: 5.0,
                h: 5.0,
            };
            let scene = Scene {
                items: vec![
                    Item::Clip(Some(clip)),
                    Item::Quad {
                        rect: full,
                        radius: 0.0,
                        color: 0x0000FF,
                    },
                    Item::Border {
                        rect: full,
                        radius: 0.0,
                        width: 2.0,
                        color: 0x0000FF,
                    },
                    Item::Clip(None),
                ],
                ..Default::default()
            };
            let mut p = Pixmap::new(20, 20, BG);
            scene.paint(&mut p, &mut ui);
            assert!(p.pixels().iter().all(|&px| px == BG), "clip at ({x}, {y})");
        }
    }

    #[test]
    fn empty_and_huge_clips_keep_their_meaning() {
        let mut ui = UiText::embedded().expect("fonts");
        let r = |x, y, w, h| Rect { x, y, w, h };
        let q = Item::Quad {
            rect: r(0.0, 0.0, 20.0, 20.0),
            radius: 0.0,
            color: 0xFF0000,
        };
        let mut paint = |clip| {
            let scene = Scene {
                items: vec![Item::Clip(Some(clip)), q.clone(), Item::Clip(None)],
            };
            let mut p = Pixmap::new(20, 20, BG);
            scene.paint(&mut p, &mut ui);
            p
        };
        let none = paint(r(1.5, 2.5, 0.0, 0.0));
        assert!(
            none.pixels().iter().all(|&c| c == BG),
            "an empty clip draws nothing"
        );
        let flat = paint(r(1.5, 2.5, 8.0, 0.0));
        assert!(
            flat.pixels().iter().all(|&c| c == BG),
            "so does a zero-height one"
        );
        let huge = paint(r(1.0, 1.0, f32::MAX, f32::MAX));
        assert_eq!(at(&huge, 5, 5), 0xFF0000);
        assert_eq!(at(&huge, 0, 0), BG, "outside the origin stays clipped");
    }

    #[test]
    fn a_clip_stops_every_primitive_at_its_box_and_lifting_it_restores_drawing() {
        let mut ui = UiText::embedded().expect("fonts");
        let r = |x, y, w, h| Rect { x, y, w, h };
        let scene = Scene {
            items: vec![
                Item::Clip(Some(r(10.0, 10.0, 20.0, 20.0))),
                Item::Quad {
                    rect: r(0.0, 0.0, 60.0, 40.0),
                    radius: 0.0,
                    color: 0xFF0000,
                },
                Item::Text(crate::scene::TextRun {
                    x: 0.0,
                    baseline: 30.0,
                    text: "Wide".into(),
                    weight: Weight::Medium,
                    px: 20.0,
                    color: 0x00FF00,
                }),
                Item::Clip(None),
                Item::Quad {
                    rect: r(50.0, 30.0, 5.0, 5.0),
                    radius: 0.0,
                    color: 0x0000FF,
                },
            ],
        };
        let mut p = Pixmap::new(60, 40, BG);
        scene.paint(&mut p, &mut ui);
        assert_eq!(at(&p, 15, 15), 0xFF0000, "inside");
        assert_eq!(at(&p, 5, 15), BG, "left of the box");
        assert_eq!(at(&p, 15, 5), BG, "above the box");
        assert_eq!(at(&p, 45, 15), BG, "right of the box");
        assert_eq!(at(&p, 52, 32), 0x0000FF, "after the clip is lifted");
        // The text starts left of the box: none of its ink shows outside it.
        let outside_ink = (0..60)
            .flat_map(|x| (0..40).map(move |y| (x, y)))
            .filter(|&(x, y)| !(10..30).contains(&x) || !(10..30).contains(&y))
            .any(|(x, y)| at(&p, x, y) == 0x00FF00);
        assert!(!outside_ink);
    }

    #[test]
    fn the_cpu_backend_draws_quads_text_and_images_in_order() {
        let mut ui = UiText::embedded().expect("fonts");
        let mut p = Pixmap::new(160, 40, BG);
        board().paint(&mut p, &mut ui);
        assert_eq!(at(&p, 1, 1), 0x23262D, "the panel");
        assert_eq!(at(&p, 30, 20), 0x4F8CFF, "the block");
        // Text sits after the block and gap: some pixel there is neither panel nor text colour fully.
        let text_ink = (76..130)
            .flat_map(|x| (8..32).map(move |y| (x, y)))
            .any(|(x, y)| at(&p, x, y) != 0x23262D);
        assert!(text_ink, "the label drew");
        let Some(Item::Image { rect, .. }) = board()
            .items
            .into_iter()
            .find(|i| matches!(i, Item::Image { .. }))
        else {
            panic!("an image")
        };
        assert_eq!(at(&p, rect.x as usize, rect.y as usize), 0x00FF00);
        assert_eq!(
            at(&p, rect.x as usize + 4, rect.y as usize),
            0x23262D,
            "clipped to the bitmap width"
        );
    }

    /// Golden: the same scene must always draw the same pixels.
    #[test]
    fn the_board_scene_has_a_stable_fingerprint() {
        let mut ui = UiText::embedded().expect("fonts");
        let mut p = Pixmap::new(160, 40, BG);
        board().paint(&mut p, &mut ui);
        assert_eq!(p.fingerprint(), (160, 40, 1630996657032951558));
    }

    fn glass(opacity: f32) -> Scene {
        use crate::scene::Material;
        Scene {
            items: vec![
                Item::Quad {
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 80.0,
                        h: 40.0,
                    },
                    radius: 0.0,
                    color: 0xFF0000,
                },
                Item::Glass {
                    rect: Rect {
                        x: 10.0,
                        y: 10.0,
                        w: 40.0,
                        h: 20.0,
                    },
                    radius: 6.0,
                    material: Material {
                        tint: 0x0000FF,
                        opacity,
                        rim: 0xFFFFFF,
                        blur: 12.0,
                        refraction: 8.0,
                    },
                },
            ],
        }
    }

    #[test]
    fn glass_tints_what_is_behind_it_and_leaves_the_rest_alone() {
        let mut ui = UiText::embedded().expect("fonts");
        let mut p = Pixmap::new(80, 40, BG);
        glass(0.5).paint(&mut p, &mut ui);
        assert_eq!(at(&p, 70, 20), 0xFF0000, "outside the glass");
        // Half blue over red, away from the rim.
        assert_eq!(at(&p, 30, 20), 0x800080, "tint over the backdrop");
        assert_ne!(at(&p, 30, 10), at(&p, 30, 20), "the rim line differs");
    }

    #[test]
    fn glass_opacity_is_clamped_and_zero_draws_only_the_rim() {
        let mut ui = UiText::embedded().expect("fonts");
        let (mut zero, mut over) = (Pixmap::new(80, 40, BG), Pixmap::new(80, 40, BG));
        glass(0.0).paint(&mut zero, &mut ui);
        glass(9.0).paint(&mut over, &mut ui);
        assert_eq!(at(&zero, 30, 20), 0xFF0000, "no tint at zero");
        assert_eq!(at(&over, 30, 20), 0x0000FF, "opacity above 1 is 1");
    }

    /// Golden: the translucent fallback must always draw the same pixels.
    #[test]
    fn the_glass_fallback_has_a_stable_fingerprint() {
        let mut ui = UiText::embedded().expect("fonts");
        let mut p = Pixmap::new(80, 40, BG);
        glass(0.5).paint(&mut p, &mut ui);
        assert_eq!(p.fingerprint(), (80, 40, 16240080630409257381));
    }

    /// Golden: a custom region splits the scene; the app's own paint lands
    /// between the halves, over what the tree drew before it and under what
    /// the tree draws after it. The app paint overlaps both halves, so a wrong
    /// split (everything before, or everything after) changes pixels.
    #[test]
    fn a_custom_region_between_two_halves_has_a_stable_fingerprint() {
        let mut ui = UiText::embedded().expect("fonts");
        let tree = Node::column().width(80.0).height(40.0).children([
            Node::row().height(10.0).fill(0x23262D, 0.0),
            Node::custom(7).grow(1.0),
            Node::row().height(10.0).fill(0x4F8CFF, 0.0),
        ]);
        let frame = compose(
            &tree,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 40.0,
            },
            &ui,
        );
        let [region] = frame.regions[..] else {
            panic!("one region")
        };
        assert_eq!(
            region.rect,
            Rect {
                x: 0.0,
                y: 10.0,
                w: 80.0,
                h: 20.0
            }
        );
        let (before, after) = frame.around(&region);
        let mut p = Pixmap::new(80, 40, BG);
        before.paint(&mut p, &mut ui);
        // The app's own paint: a stand-in for terminal cells, spilling 5px
        // into each neighbour so the order of the three layers shows.
        let spill = Rect {
            y: region.rect.y - 5.0,
            h: region.rect.h + 10.0,
            ..region.rect
        };
        p.fill(spill, 0.0, 0xFF8800);
        after.paint(&mut p, &mut ui);
        assert_eq!(at(&p, 40, 2), 0x23262D, "drawn before the region");
        assert_eq!(
            at(&p, 40, 7),
            0xFF8800,
            "the app's paint, over what came before"
        );
        assert_eq!(at(&p, 40, 20), 0xFF8800, "the app's paint");
        assert_eq!(
            at(&p, 40, 32),
            0x4F8CFF,
            "drawn after, over the app's spill"
        );
        assert_eq!(at(&p, 40, 37), 0x4F8CFF, "drawn after");
        assert_eq!(p.fingerprint(), (80, 40, 14925245843903122773));
    }

    #[test]
    fn a_fill_item_paints_what_fill_path_paints() {
        let lines = vec![vec![(2.0, 2.0), (18.0, 2.0), (2.0, 18.0)]];
        let mut direct = Pixmap::new(20, 20, BG);
        direct.fill_path(&lines, 0x4F8CFF);
        let scene = Scene {
            items: vec![Item::Fill {
                lines: Arc::new(lines),
                color: 0x4F8CFF,
            }],
        };
        let mut drawn = Pixmap::new(20, 20, BG);
        scene.paint(&mut drawn, &mut UiText::embedded().expect("fonts"));
        assert_eq!(drawn.pixels(), direct.pixels());
        assert_eq!(at(&drawn, 4, 4), 0x4F8CFF);
        assert_eq!(at(&drawn, 16, 16), BG);
    }
}
