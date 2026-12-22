//! The glass Mill Board on the GPU against the CPU (card #1885): a populated,
//! scrolled list and an open card with its sheet, popover and toast. Needs an
//! adapter: with none the tests say so and pass, unless
//! `RUSTY_RENDER_WGPU_REQUIRE` is set (CI with a software Vulkan driver).

use rusty_board_ui::paint::scene_with;
use rusty_board_ui::tab::{Head, Line, Over, Popover, Sheet, Shown, Status};
use rusty_render::{Chrome, Flags, Item, Pixmap, Theme, UiText};
use rusty_render_wgpu::Gpu;
use rusty_ui::Skin;

const VIEW: (f32, f32) = (720.0, 520.0);
/// How far a glass surface's blur and shadow reach past its rect.
const REACH: f32 = 28.0;

fn gpu() -> Option<Gpu> {
    match Gpu::headless(wgpu::Backends::all()) {
        Ok(g) => Some(g),
        Err(e) => {
            assert!(
                std::env::var_os("RUSTY_RENDER_WGPU_REQUIRE").is_none(),
                "a GPU is required here: {e}"
            );
            eprintln!("skipped: {e}");
            None
        }
    }
}

fn head(label: &str, count: usize, picked: bool) -> Head {
    Head {
        label: label.into(),
        count,
        picked,
    }
}

fn list() -> Shown {
    Shown {
        project: "wheelhouse".into(),
        needs: vec![],
        needs_total: 0,
        stones: vec![],
        heads: vec![head("Backlog", 12, false), head("Ready", 14, true)],
        lines: (0..14)
            .map(|i| Line {
                id: format!("card-{i}"),
                title: format!("Render pilot G{i}: a card title long enough to need fitting"),
                detail: "wheelhouse  claude-cloud  wgpu".into(),
                picked: i == 6,
            })
            .collect(),
        status: Status::Ready,
        detail: None,
        backend: Some("GPU"),
        over: Over::default(),
    }
}

fn open_card() -> Shown {
    Shown {
        detail: Some(vec![
            "#1885 Glass chrome still owed".into(),
            "column: ready".into(),
            "me (note): the tab strip wash shipped".into(),
        ]),
        over: Over {
            toast: Some("Moved to Done.".into()),
            popover: Some(Popover {
                rows: vec![("Review".into(), false), ("Done".into(), true)],
                hint: "Up and Down choose, Right moves",
            }),
            sheet: Some(Sheet {
                title: "Comment: note, resolves nothing".into(),
                hint: "Enter: send  ·  Esc: discard".into(),
                text: "> draft_".into(),
            }),
        },
        ..list()
    }
}

fn near(r: &rusty_render::Rect, x: usize, y: usize) -> bool {
    let (x, y) = (x as f32, y as f32);
    x >= r.x - REACH && x <= r.x + r.w + REACH && y >= r.y - REACH && y <= r.y + r.h + REACH
}

/// Draw `what` on both backends; outside the glass the two agree, and the
/// glass changes what is behind it on the GPU.
fn golden(what: &Shown, skip: usize, glass_at_least: usize) {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let chrome = Chrome::from_theme(&Theme::default());
    let look = Skin::new(&chrome, 1.0);
    let (scene, (w, h)) = scene_with(what, skip, look, Some(Flags::default()), &mut ui, VIEW);
    let glass: Vec<_> = scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glass { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect();
    assert!(
        glass.len() >= glass_at_least,
        "{} glass surfaces",
        glass.len()
    );
    for r in &glass {
        assert!(r.x >= 0.0 && r.y >= 0.0, "{r:?}");
        assert!(r.x + r.w <= w as f32 && r.y + r.h <= h as f32, "{r:?}");
    }
    let mut cpu = Pixmap::clear(w, h);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g.paint(&scene, &mut ui, (w, h), None).expect("paint");
    let (mut worst, mut changed) = (0u32, 0usize);
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (cpu.pixels()[y * w + x], gpu.pixels()[y * w + x]);
            let d = (0..3)
                .map(|s| ((a >> (8 * s)) & 255).abs_diff((b >> (8 * s)) & 255))
                .max()
                .unwrap_or(0);
            if glass.iter().any(|r| near(r, x, y)) {
                changed += usize::from(d > 2);
            } else {
                worst = worst.max(d);
            }
        }
    }
    eprintln!(
        "{} glass; worst outside {worst}; changed near {changed}",
        glass.len()
    );
    assert!(worst <= 3, "off by {worst} away from the glass");
    assert!(
        changed > 100,
        "the GPU glass blurs: only {changed} pixels differ"
    );
}

#[test]
fn the_scrolled_glass_board_matches_the_cpu_away_from_the_glass() {
    golden(&list(), 5, 2);
}

#[test]
fn the_open_card_with_its_overlays_matches_the_cpu_away_from_the_glass() {
    golden(&open_card(), 0, 4);
}
