//! The frame budget: what drawing fixed scenes costs, counted exactly (passes,
//! draw calls, copies, bytes, allocations) and timed (wall time per frame,
//! with readback). With `RENDER_BUDGET_OUT=<file>` the numbers are written as
//! JSON for `.github/scripts/render_budget.py`, which compares a PR with its
//! base. Skipped where there is no GPU, like the goldens.

use std::fmt::Write as _;
use std::time::Instant;

use rusty_render::{Item, Material, Rect, Scene, UiText};
use rusty_render_wgpu::{Gpu, Stats};

const SIZE: (usize, usize) = (1280, 720);
const BG: u32 = 0x101820;
const FRAMES: usize = 20;

fn gpu() -> Option<Gpu> {
    match Gpu::headless(wgpu::Backends::all()) {
        Ok(g) => Some(g),
        Err(_) if std::env::var_os("RUSTY_RENDER_WGPU_REQUIRE").is_none() => None,
        Err(e) => panic!("no GPU and RUSTY_RENDER_WGPU_REQUIRE is set: {e:?}"),
    }
}

/// A striped backdrop with `panels` glass panels in a grid over it. `gap` is
/// the space between panels: wider than the glass reach, they share one
/// backdrop capture; closer, each needs its own.
fn scene(panels: usize, gap: f32) -> Scene {
    let mut s = Scene::default();
    for i in 0..64 {
        s.items.push(Item::Quad {
            rect: Rect {
                x: i as f32 * 20.0,
                y: 0.0,
                w: 20.0,
                h: SIZE.1 as f32,
            },
            radius: 0.0,
            color: if i % 2 == 0 { 0x203040 } else { 0x405060 },
        });
    }
    for n in 0..panels {
        let (col, row) = ((n % 6) as f32, (n / 6) as f32);
        s.items.push(Item::Glass {
            rect: Rect {
                x: 20.0 + col * (120.0 + gap),
                y: 20.0 + row * (90.0 + gap),
                w: 120.0,
                h: 90.0,
            },
            radius: 10.0,
            material: Material {
                tint: 0x4F8CFF,
                opacity: 0.35,
                rim: 0xFFFFFF,
                blur: 12.0,
                refraction: 8.0,
            },
        });
    }
    s
}

struct Row {
    name: &'static str,
    stats: Stats,
    ms: f64,
}

fn measure(g: &mut Gpu, ui: &mut UiText, name: &'static str, panels: usize, gap: f32) -> Row {
    let s = scene(panels, gap);
    // The first frame builds targets and uploads; the budget is the steady state.
    g.paint(&s, ui, SIZE, Some(BG)).expect("first frame");
    let mut took = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        let t = Instant::now();
        g.paint(&s, ui, SIZE, Some(BG)).expect("frame");
        took.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    took.sort_by(f64::total_cmp);
    Row {
        name,
        stats: g.stats(),
        ms: took[took.len() / 2],
    }
}

#[test]
fn the_frame_budget_of_fixed_scenes() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let rows = [
        measure(&mut g, &mut ui, "plain", 0, 60.0),
        measure(&mut g, &mut ui, "glass_1", 1, 60.0),
        measure(&mut g, &mut ui, "glass_8", 8, 60.0),
        measure(&mut g, &mut ui, "glass_28", 28, 60.0),
        measure(&mut g, &mut ui, "glass_8_close", 8, 20.0),
    ];
    for r in &rows {
        // A repeated frame makes nothing new on the GPU, except what `paint`
        // itself makes to read the frame back (a target and a buffer).
        assert_eq!(r.stats.allocations, 0, "{}: {:?}", r.name, r.stats);
    }
    // Panels apart share one backdrop: the passes do not grow with their count.
    let passes = |i: usize| rows[i].stats.passes;
    assert_eq!(passes(1), passes(2));
    assert_eq!(passes(1), passes(3));
    // Panels within reach of each other each capture their own.
    assert!(passes(4) > passes(2), "{:?}", rows[4].stats);
    if let Some(path) = std::env::var_os("RENDER_BUDGET_OUT") {
        let mut json = String::from("{\n");
        for (i, r) in rows.iter().enumerate() {
            let s = &r.stats;
            let _ = writeln!(
                json,
                "  \"{}\": {{\"passes\": {}, \"draws\": {}, \"copies\": {}, \"instance_bytes\": {}, \"allocations\": {}, \"ms\": {:.3}}}{}",
                r.name,
                s.passes,
                s.draws,
                s.copies,
                s.instance_bytes,
                s.allocations,
                r.ms,
                if i + 1 < rows.len() { "," } else { "" }
            );
        }
        json.push_str("}\n");
        std::fs::write(path, json).expect("write the budget");
    }
}
