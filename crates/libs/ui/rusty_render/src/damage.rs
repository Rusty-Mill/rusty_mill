//! Damage: which parts of a frame differ from the last one. A backend that
//! keeps its previous frame redraws only these regions; a still scene has
//! none. Glass reads what is behind it, so a change under a glass surface also
//! damages that surface, out to the distance its blur and bend can reach.

use crate::paint::Rect;
use crate::scene::{Item, Material, Scene};

/// How far past a glass shape its backdrop is read, px: the bend
/// ([`MAX_REFRACTION`] plus 12% dispersion) and an eighth-size texel's filter.
/// The wgpu backend captures exactly this margin.
pub const GLASS_REACH: f32 = 48.0;

/// The most a glass edge may bend its backdrop, px. Beyond it a backend clamps.
pub const MAX_REFRACTION: f32 = 24.0;

impl Material {
    /// Whether this material blurs or bends what is behind it (and so reads
    /// pixels beyond its own box), rather than only tinting it.
    pub fn reads_around(&self) -> bool {
        self.blur > 0.0 || self.refraction > 0.0
    }
}

/// Widest advance per character, in ems. Wide capitals such as `W` advance about 1.09 em and
/// a font may add side bearings, so this keeps a wide margin.
const TEXT_ADVANCE_EM: f32 = 1.5;

/// A box that holds everything `item` can draw. Text is bounded by
/// [`TEXT_ADVANCE_EM`] per character, since its true width needs the font; over-bounding
/// only enlarges the dirty area, so it errs wide.
pub fn bounds(item: &Item) -> Rect {
    match item {
        Item::Clip(r) => r.unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        }),
        Item::Quad { rect, .. }
        | Item::Border { rect, .. }
        | Item::Glass { rect, .. }
        | Item::Image { rect, .. } => *rect,
        Item::Stroke { lines, width, .. } => crate::vector::bounds(lines, *width),
        Item::Fill { lines, .. } => crate::vector::bounds(lines, 0.0),
        Item::Text(t) => Rect {
            x: t.x - t.px * 0.2,
            y: t.baseline - t.px * 1.2,
            w: t.text.chars().count() as f32 * t.px * TEXT_ADVANCE_EM + t.px * 0.4,
            h: t.px * 1.8,
        },
    }
}

fn touches(a: &Rect, b: &Rect) -> bool {
    a.x <= b.x + b.w && b.x <= a.x + a.w && a.y <= b.y + b.h && b.y <= a.y + a.h
}

fn inflate(r: &Rect, by: f32) -> Rect {
    Rect {
        x: r.x - by,
        y: r.y - by,
        w: r.w + 2.0 * by,
        h: r.h + 2.0 * by,
    }
}

fn union(a: &Rect, b: &Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// Join rectangles that touch until none do.
fn merged(mut rects: Vec<Rect>) -> Vec<Rect> {
    let mut i = 0;
    while i < rects.len() {
        match (i + 1..rects.len()).find(|&j| touches(&rects[i], &rects[j])) {
            Some(j) => {
                rects[i] = union(&rects[i], &rects[j]);
                rects.swap_remove(j);
                i = 0;
            }
            None => i += 1,
        }
    }
    rects
}

/// The clip in force at each item of `scene`.
fn clips(scene: &Scene) -> Vec<Option<Rect>> {
    let mut at = None;
    scene
        .items
        .iter()
        .map(|item| {
            if let Item::Clip(r) = item {
                at = *r;
            }
            at
        })
        .collect()
}

/// The regions where `new` can differ from `old`, as disjoint boxes. Items are
/// compared by position, so an insertion damages everything from there on:
/// conservative, never short.
pub fn damage(old: &Scene, new: &Scene) -> Vec<Rect> {
    // (index of the item that changed, its box)
    let mut dirty: Vec<(usize, Rect)> = Vec::new();
    let (old_clips, new_clips) = (clips(old), clips(new));
    for i in 0..old.items.len().max(new.items.len()) {
        let (a, b) = (old.items.get(i), new.items.get(i));
        // An item drawn under a different clip shows different pixels even when
        // it is unchanged, so the clip in force counts as part of the item.
        if a == b && old_clips.get(i) == new_clips.get(i) {
            continue;
        }
        // A clip box marks what it clips; lifting a clip changes no pixel itself.
        for it in [a, b].into_iter().flatten() {
            if !matches!(it, Item::Clip(None)) {
                dirty.push((i, bounds(it)));
            }
        }
    }
    // A glass item shows what is below it, so a change at a lower index
    // within its reach damages it too, and its own box then counts in turn.
    let mut settled = vec![false; new.items.len()];
    loop {
        let mut grew = false;
        for (i, item) in new.items.iter().enumerate() {
            let Item::Glass { rect, material, .. } = item else {
                continue;
            };
            if settled[i] {
                continue;
            }
            let reach = if material.reads_around() {
                GLASS_REACH
            } else {
                0.0
            };
            let seen = inflate(rect, reach);
            if dirty.iter().any(|(src, r)| *src < i && touches(&seen, r)) {
                dirty.push((i, *rect));
                settled[i] = true;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    merged(dirty.into_iter().map(|(_, r)| r).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn quad(rect: Rect, color: u32) -> Item {
        Item::Quad {
            rect,
            radius: 0.0,
            color,
        }
    }

    fn glass(rect: Rect, blur: f32) -> Item {
        Item::Glass {
            rect,
            radius: 4.0,
            material: Material {
                tint: 0x4F8CFF,
                opacity: 0.4,
                rim: 0xFFFFFF,
                blur,
                refraction: 0.0,
            },
        }
    }

    fn scene(items: Vec<Item>) -> Scene {
        Scene { items }
    }

    #[test]
    fn lifting_a_clip_damages_what_it_was_hiding() {
        let q = Item::Quad {
            rect: r(0.0, 0.0, 100.0, 100.0),
            radius: 0.0,
            color: 1,
        };
        let clip = Item::Clip(Some(r(0.0, 0.0, 10.0, 10.0)));
        let old = Scene {
            items: vec![clip, q.clone(), Item::Clip(None)],
        };
        let new = Scene {
            items: vec![Item::Clip(None), q, Item::Clip(None)],
        };
        let d = damage(&old, &new);
        assert!(d.iter().any(|b| b.w >= 100.0 && b.h >= 100.0), "{d:?}");
    }

    #[test]
    fn a_still_scene_has_no_damage() {
        let s = scene(vec![
            quad(r(0.0, 0.0, 50.0, 50.0), 1),
            glass(r(10.0, 10.0, 20.0, 20.0), 12.0),
        ]);
        assert!(damage(&s, &s.clone()).is_empty());
        assert!(damage(&Scene::default(), &Scene::default()).is_empty());
    }

    #[test]
    fn a_changed_item_damages_where_it_was_and_where_it_is() {
        let a = scene(vec![quad(r(0.0, 0.0, 10.0, 10.0), 1)]);
        let b = scene(vec![quad(r(100.0, 0.0, 10.0, 10.0), 1)]);
        let d = damage(&a, &b);
        assert_eq!(d.len(), 2);
        assert!(d.contains(&r(0.0, 0.0, 10.0, 10.0)));
        assert!(d.contains(&r(100.0, 0.0, 10.0, 10.0)));
    }

    #[test]
    fn added_and_removed_items_are_damage() {
        let a = scene(vec![quad(r(0.0, 0.0, 10.0, 10.0), 1)]);
        let b = scene(vec![
            quad(r(0.0, 0.0, 10.0, 10.0), 1),
            quad(r(50.0, 50.0, 5.0, 5.0), 2),
        ]);
        assert_eq!(damage(&a, &b), vec![r(50.0, 50.0, 5.0, 5.0)]);
        assert_eq!(damage(&b, &a), vec![r(50.0, 50.0, 5.0, 5.0)]);
    }

    #[test]
    fn a_change_under_a_blurring_glass_damages_the_glass() {
        let g = glass(r(100.0, 100.0, 40.0, 40.0), 12.0);
        let a = scene(vec![quad(r(70.0, 100.0, 10.0, 10.0), 1), g.clone()]);
        let b = scene(vec![quad(r(70.0, 100.0, 10.0, 10.0), 2), g]);
        // Within reach (20 px away, reach 48): the glass is damaged.
        let d = damage(&a, &b);
        assert!(d.iter().any(|x| x.contains(120.0, 120.0)), "{d:?}");
    }

    #[test]
    fn a_change_beyond_reach_leaves_the_glass_alone() {
        let g = glass(r(100.0, 100.0, 40.0, 40.0), 12.0);
        let a = scene(vec![quad(r(400.0, 400.0, 10.0, 10.0), 1), g.clone()]);
        let b = scene(vec![quad(r(400.0, 400.0, 10.0, 10.0), 2), g]);
        assert_eq!(damage(&a, &b), vec![r(400.0, 400.0, 10.0, 10.0)]);
    }

    #[test]
    fn a_change_above_the_glass_does_not_damage_it() {
        let g = glass(r(100.0, 100.0, 40.0, 40.0), 12.0);
        let a = scene(vec![g.clone(), quad(r(110.0, 110.0, 5.0, 5.0), 1)]);
        let b = scene(vec![g, quad(r(110.0, 110.0, 5.0, 5.0), 2)]);
        assert_eq!(damage(&a, &b), vec![r(110.0, 110.0, 5.0, 5.0)]);
    }

    #[test]
    fn a_tint_only_glass_reads_only_its_own_box() {
        let g = glass(r(100.0, 100.0, 40.0, 40.0), 0.0);
        let near = scene(vec![quad(r(70.0, 100.0, 10.0, 10.0), 1), g.clone()]);
        let moved = scene(vec![quad(r(70.0, 100.0, 10.0, 10.0), 2), g.clone()]);
        assert_eq!(damage(&near, &moved), vec![r(70.0, 100.0, 10.0, 10.0)]);
        // Under it, though, it must be redrawn.
        let under_a = scene(vec![quad(r(110.0, 110.0, 5.0, 5.0), 1), g.clone()]);
        let under_b = scene(vec![quad(r(110.0, 110.0, 5.0, 5.0), 2), g]);
        assert!(
            damage(&under_a, &under_b)
                .iter()
                .any(|x| x.contains(101.0, 101.0))
        );
    }

    #[test]
    fn damage_spreads_through_a_chain_of_glass() {
        let g1 = glass(r(100.0, 0.0, 40.0, 40.0), 12.0);
        let g2 = glass(r(180.0, 0.0, 40.0, 40.0), 12.0); // 40 px from g1, 90 from the quad: only g1 reaches it
        let a = scene(vec![
            quad(r(80.0, 0.0, 10.0, 10.0), 1),
            g1.clone(),
            g2.clone(),
        ]);
        let b = scene(vec![quad(r(80.0, 0.0, 10.0, 10.0), 2), g1, g2]);
        let d = damage(&a, &b);
        assert!(d.iter().any(|x| x.contains(185.0, 5.0)), "{d:?}");
    }

    #[test]
    fn touching_boxes_are_joined_and_far_ones_are_not() {
        let a = scene(vec![
            quad(r(0.0, 0.0, 10.0, 10.0), 1),
            quad(r(10.0, 0.0, 10.0, 10.0), 1),
            quad(r(500.0, 500.0, 10.0, 10.0), 1),
        ]);
        let b = scene(vec![
            quad(r(0.0, 0.0, 10.0, 10.0), 2),
            quad(r(10.0, 0.0, 10.0, 10.0), 2),
            quad(r(500.0, 500.0, 10.0, 10.0), 2),
        ]);
        let mut d = damage(&a, &b);
        d.sort_by(|p, q| p.x.total_cmp(&q.x));
        assert_eq!(
            d,
            vec![r(0.0, 0.0, 20.0, 10.0), r(500.0, 500.0, 10.0, 10.0)]
        );
    }

    #[test]
    fn text_bounds_hold_wide_glyphs() {
        use crate::scene::TextRun;
        use crate::text::Weight;
        // `W` advances about 1.09 em, so one em per character would cut the run short.
        let t = Item::Text(TextRun {
            x: 0.0,
            baseline: 20.0,
            text: "WWWWWWWWWW".into(),
            weight: Weight::Regular,
            px: 10.0,
            color: 0,
        });
        let b = bounds(&t);
        assert!(b.x + b.w >= 10.0 * 10.9);
    }

    #[test]
    fn text_bounds_hold_the_run() {
        use crate::scene::TextRun;
        use crate::text::Weight;
        let t = Item::Text(TextRun {
            x: 10.0,
            baseline: 30.0,
            text: "Board".into(),
            weight: Weight::Regular,
            px: 14.0,
            color: 0,
        });
        let b = bounds(&t);
        assert!(b.x <= 10.0 && b.x + b.w >= 10.0 + 5.0 * 7.0);
        assert!(b.y <= 30.0 - 12.0 && b.y + b.h >= 30.0 + 4.0);
    }
}
