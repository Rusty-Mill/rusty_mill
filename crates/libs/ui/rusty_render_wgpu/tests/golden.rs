//! The GPU frame against the CPU one. Needs an adapter: with none the tests
//! say so and pass, unless `RUSTY_RENDER_WGPU_REQUIRE` is set (CI with a
//! software Vulkan driver sets it).

use std::sync::Arc;

use rusty_render::paint::CLEAR;
use rusty_render::{Item, Node, Pixmap, Rect, Scene, TextRun, UiText, Weight, compose};
use rusty_render_wgpu::{Error, Gpu};

const BG: u32 = 0x14161A;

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

/// A board-like scene: rounded fills, borders, both weights, an image.
fn board(w: f32, h: f32, ui: &UiText) -> Scene {
    let img: Arc<[u32]> = (0..24 * 12)
        .map(|i| (i as u32).wrapping_mul(2654435761) & 0xFFFFFF)
        .collect::<Vec<_>>()
        .into();
    let card = |t: &str, d: &str| {
        Node::column()
            .pad(8.0)
            .gap(3.0)
            .fill(0x1C1F25, 6.0)
            .border(1.0, 0x2E323B)
            .children([
                Node::text(t, Weight::Medium, 13.0, 0xE6E8EC),
                Node::text(d, Weight::Regular, 11.5, 0x9AA0AB),
            ])
    };
    let tree = Node::column().pad(10.0).gap(6.0).fill(BG, 8.0).children([
        Node::row().gap(8.0).children([
            Node::text("Mill Board", Weight::Medium, 15.0, 0xE6E8EC),
            Node::image(24, img),
        ]),
        card("#1833 Render pilot G4", "wheelhouse  claude-cloud  wgpu"),
        card(
            "#1834 Render pilot G5",
            "gated on G4: Qwerty, jumps over the lazy dog",
        ),
        Node::row().gap(6.0).children([
            Node::column().width(40.0).height(14.0).fill(0x4F8CFF, 7.0),
            Node::column().width(30.0).height(14.0).fill(0xE5484D, 3.5),
        ]),
    ]);
    compose(
        &tree,
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        },
        ui,
    )
    .scene
}

/// Per-channel difference of two opaque or see-through pixmaps.
fn compare(cpu: &Pixmap, gpu: &Pixmap) -> (u32, usize) {
    assert_eq!((cpu.width, cpu.height), (gpu.width, gpu.height));
    let (mut worst, mut over) = (0u32, 0usize);
    for (&a, &b) in cpu.pixels().iter().zip(gpu.pixels()) {
        if (a == CLEAR) != (b == CLEAR) {
            // A corner pixel with next to no coverage: transparent on one side.
            let other = if a == CLEAR { b } else { a };
            assert!(other & 0xFFFFFF <= 0x030303, "{a:06X} vs {b:06X}");
            continue;
        }
        let d = (0..3)
            .map(|s| ((a >> (8 * s)) & 255).abs_diff((b >> (8 * s)) & 255))
            .max()
            .unwrap_or(0);
        worst = worst.max(d);
        over += usize::from(d > 1);
    }
    (worst, over)
}

#[test]
fn the_gpu_frame_matches_the_cpu_frame() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    for (w, h, scale) in [
        (320usize, 150usize, 1.0f32),
        (200, 90, 1.0),
        (460, 260, 2.0),
    ] {
        let scene = board(w as f32 / scale, h as f32 / scale, &ui);
        let mut cpu = Pixmap::new(w, h, BG);
        scene.paint(&mut cpu, &mut ui);
        let gpu = g.paint(&scene, &mut ui, (w, h), Some(BG)).expect("paint");
        let drawn = gpu.pixels().iter().filter(|&&p| p != BG).count();
        assert!(drawn > 500, "{w}x{h}: only {drawn} pixels drawn");
        let (worst, over) = compare(&cpu, &gpu);
        eprintln!("{w}x{h}: worst {worst}, over 1: {over}");
        assert!(worst <= 2, "{w}x{h}: off by {worst}");
        assert!(
            over * 200 < w * h,
            "{w}x{h}: {over} pixels off by more than 1"
        );
    }
}

#[test]
fn a_see_through_target_keeps_its_clear_corners() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let scene = board(120.0, 60.0, &ui);
    let mut cpu = Pixmap::clear(120, 60);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g.paint(&scene, &mut ui, (120, 60), None).expect("paint");
    assert!(gpu.see_through);
    assert_eq!(gpu.pixels()[0], CLEAR, "the rounded corner lets through");
    let (worst, _) = compare(&cpu, &gpu);
    assert!(worst <= 2, "off by {worst}");
}

#[test]
fn a_second_frame_reuses_the_atlas_and_draws_the_same() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let scene = board(200.0, 90.0, &ui);
    let first = g
        .paint(&scene, &mut ui, (200, 90), Some(BG))
        .expect("paint");
    let again = g
        .paint(&scene, &mut ui, (200, 90), Some(BG))
        .expect("paint");
    assert_eq!(first, again);
}

#[test]
fn a_scene_wider_than_its_target_is_clipped_not_an_error() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let scene = board(400.0, 200.0, &ui);
    let mut cpu = Pixmap::new(100, 50, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (100, 50), Some(BG))
        .expect("paint");
    assert!(compare(&cpu, &gpu).0 <= 2);
}

/// A frame too big for the atlas is an error, and the glyphs it half
/// placed are forgotten: the next frame draws as the CPU does.
#[test]
fn an_oversized_frame_leaves_the_atlas_usable() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let huge = Scene {
        items: (40..=140)
            .map(|px| {
                Item::Text(TextRun {
                    x: 0.0,
                    baseline: 20.0,
                    text: "MWQ@".into(),
                    weight: Weight::Regular,
                    px: px as f32,
                    color: 0xFFFFFF,
                })
            })
            .collect(),
    };
    let r = g.paint(&huge, &mut ui, (64, 64), Some(BG));
    assert!(matches!(r, Err(Error::AtlasFull)), "{:?}", r.err());
    let scene = board(200.0, 90.0, &ui);
    let mut cpu = Pixmap::new(200, 90, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (200, 90), Some(BG))
        .expect("paint");
    assert!(compare(&cpu, &gpu).0 <= 2);
}

/// The same pixels read at two row widths are two images.
#[test]
fn one_bitmap_drawn_at_two_widths_matches_the_cpu() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let pixels: Arc<[u32]> = (0..6u32)
        .map(|i| 0x30_0000 + i * 0x2A_1507)
        .collect::<Vec<_>>()
        .into();
    let at = |x, width| Item::Image {
        rect: Rect {
            x,
            y: 1.0,
            w: 3.0,
            h: 2.0,
        },
        width,
        pixels: Arc::clone(&pixels),
    };
    let scene = Scene {
        items: vec![at(1.0, 3), at(6.0, 2)],
    };
    let mut cpu = Pixmap::new(12, 5, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g.paint(&scene, &mut ui, (12, 5), Some(BG)).expect("paint");
    assert_eq!(compare(&cpu, &gpu).0, 0);
}

#[test]
fn an_empty_target_is_refused_not_drawn() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let r = g.paint(&Scene::default(), &mut ui, (0, 10), Some(BG));
    assert!(matches!(r, Err(Error::TooLarge { .. })));
}

/// The no-GPU path, which every machine can run: an instance with no
/// backends has no adapter, and that is an error to fall back on.
#[test]
fn no_adapter_is_an_error_to_fall_back_on() {
    let r = Gpu::headless(wgpu::Backends::empty());
    assert!(matches!(r, Err(Error::NoAdapter)), "{:?}", r.err());
}

/// A headless adapter names itself, so a log line can say which GPU drew.
#[test]
fn an_adapter_names_itself() {
    let Some(g) = gpu() else { return };
    let name = g.adapter_name();
    assert!(name.contains('(') && !name.starts_with("unknown"), "{name}");
}

/// Vertical 4-px stripes with a glass panel over them.
fn striped(opacity: f32, blur: f32) -> Scene {
    use rusty_render::Material;
    let mut scene = Scene::default();
    for i in 0..40 {
        scene.items.push(Item::Quad {
            rect: Rect {
                x: i as f32 * 4.0,
                y: 0.0,
                w: 4.0,
                h: 100.0,
            },
            radius: 0.0,
            color: if i % 2 == 0 { 0x000000 } else { 0xFFFFFF },
        });
    }
    scene.items.push(Item::Glass {
        rect: Rect {
            x: 40.0,
            y: 20.0,
            w: 80.0,
            h: 60.0,
        },
        radius: 10.0,
        material: Material {
            tint: 0x4F8CFF,
            opacity,
            rim: 0xFFFFFF,
            blur,
            refraction: 0.0,
        },
    });
    scene
}

/// Spread of the red channel across the panel's middle row.
fn contrast(p: &Pixmap) -> u32 {
    let row = &p.pixels()[50 * p.width..51 * p.width];
    let reds = row[56..104].iter().map(|c| (c >> 16) & 255);
    reds.clone().max().unwrap_or(0) - reds.min().unwrap_or(0)
}

#[test]
fn glass_blurs_what_is_behind_it_and_leaves_the_rest_alone() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let scene = striped(0.0, 24.0);
    let mut cpu = Pixmap::new(160, 100, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (160, 100), Some(BG))
        .expect("paint");
    // Outside the panel (and its 2-px rim) the two renderers agree.
    for y in 0..100 {
        for x in (0..160).filter(|x| !(37..123).contains(x) || !(17..83).contains(&y)) {
            let (a, b) = (cpu.pixels()[y * 160 + x], gpu.pixels()[y * 160 + x]);
            assert_eq!(a, b, "({x},{y})");
        }
    }
    // The CPU fallback shows the stripes sharp; the GPU glass softens them.
    assert!(contrast(&cpu) > 200, "cpu {}", contrast(&cpu));
    assert!(
        contrast(&gpu) < contrast(&cpu) / 2,
        "gpu {}",
        contrast(&gpu)
    );
}

#[test]
fn opaque_glass_shows_its_tint() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let gpu = g
        .paint(&striped(1.0, 24.0), &mut ui, (160, 100), Some(BG))
        .expect("paint");
    let c = gpu.pixels()[50 * 160 + 80];
    for (s, want) in [(16, 0x4F), (8, 0x8C), (0, 0xFF)] {
        assert!(((c >> s) & 255).abs_diff(want) <= 2, "{c:06X}");
    }
}

#[test]
fn a_slow_governor_step_down_draws_the_cpu_fallback() {
    use rusty_render_wgpu::Quality;
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let scene = striped(0.35, 24.0);
    g.set_quality(Quality::Fallback);
    let mut cpu = Pixmap::new(160, 100, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (160, 100), Some(BG))
        .expect("paint");
    let (worst, over) = compare(&cpu, &gpu);
    assert!(worst <= 2, "off by {worst}");
    assert!(over * 200 < 160 * 100, "{over} pixels off by more than 1");
}

#[test]
fn glass_without_blur_shows_the_backdrop_sharp() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let scene = striped(0.0, 0.0);
    let mut cpu = Pixmap::new(160, 100, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (160, 100), Some(BG))
        .expect("paint");
    assert!(contrast(&gpu) > 200, "gpu {}", contrast(&gpu));
}

#[test]
fn clear_glass_over_nothing_stays_transparent() {
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let mut scene = striped(0.0, 12.0);
    scene.items.drain(..40); // only the panel is left
    let gpu = g.paint(&scene, &mut ui, (160, 100), None).expect("paint");
    assert_eq!(gpu.pixels()[50 * 160 + 80], CLEAR);
}

#[test]
fn a_panel_over_a_panel_shows_the_one_below() {
    use rusty_render::Material;
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let panel = |tint, w| Item::Glass {
        rect: Rect {
            x: 20.0,
            y: 20.0,
            w,
            h: 60.0,
        },
        radius: 0.0,
        material: Material {
            tint,
            opacity: 0.5,
            rim: 0xFFFFFF,
            blur: 0.0,
            refraction: 0.0,
        },
    };
    let mut scene = Scene::default();
    scene.items.push(panel(0xFF0000, 100.0));
    scene.items.push(panel(0x0000FF, 100.0));
    // A panel just beside the others (no overlap) is still blurred over them.
    scene.items.push(Item::Glass {
        rect: Rect {
            x: 121.0,
            y: 20.0,
            w: 30.0,
            h: 60.0,
        },
        radius: 0.0,
        material: Material {
            tint: 0x000000,
            opacity: 0.0,
            rim: 0x000000,
            blur: 24.0,
            refraction: 0.0,
        },
    });
    let out = g
        .paint(&scene, &mut ui, (160, 100), Some(0x000000))
        .expect("paint");
    // Black, then half red, then half blue over that: red 0x40, blue 0x80.
    let c = out.pixels()[50 * 160 + 70];
    assert!(((c >> 16) & 255).abs_diff(0x40) <= 3, "{c:06X}");
    assert!((c & 255).abs_diff(0x80) <= 3, "{c:06X}");
    // Its blurred backdrop includes the panels' tint, so it is not black.
    assert_ne!(out.pixels()[50 * 160 + 122] & 0xFFFFFF, 0);
}

#[test]
fn clear_glass_over_translucent_glass_changes_nothing() {
    use rusty_render::Material;
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let panel = |tint, opacity, w| Item::Glass {
        rect: Rect {
            x: 10.0,
            y: 10.0,
            w,
            h: 60.0,
        },
        radius: 0.0,
        material: Material {
            tint,
            opacity,
            rim: 0x000000,
            blur: 0.0,
            refraction: 0.0,
        },
    };
    let mut one = Scene::default();
    one.items.push(panel(0xFF0000, 0.5, 100.0));
    let mut two = one.clone();
    two.items.push(panel(0x000000, 0.0, 60.0));
    let a = g.paint(&one, &mut ui, (160, 100), None).expect("paint");
    let b = g.paint(&two, &mut ui, (160, 100), None).expect("paint");
    assert_eq!(a.pixels()[40 * 160 + 40], b.pixels()[40 * 160 + 40]);
}

/// Strokes (a line, a bezier path, a rotated path) under a clip: the GPU
/// draws the CPU's pixels.
#[test]
fn strokes_match_the_cpu() {
    use rusty_render::{Transform, vector};
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let stroke = |lines, width, color| Item::Stroke {
        lines: Arc::new(lines),
        width,
        color,
    };
    let rot = Transform::translate(60.0, 20.0).after(&Transform::rotate(0.5));
    let scene = Scene {
        items: vec![
            stroke(
                vec![vec![(4.0, 4.0), (50.5, 12.0), (30.0, 40.0)]],
                2.0,
                0xE6E8EC,
            ),
            stroke(
                vector::path_lines("M2 20C10 2 22 38 30 20", &Transform::translate(10.0, 20.0)),
                1.5,
                0x4F8CFF,
            ),
            Item::Clip(Some(Rect {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 30.0,
            })),
            stroke(vector::path_lines("M0 0h30v20z", &rot), 3.0, 0xE5484D),
            Item::Clip(None),
        ],
    };
    let mut cpu = Pixmap::new(100, 64, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (100, 64), Some(BG))
        .expect("paint");
    let drawn = gpu.pixels().iter().filter(|&&p| p != BG).count();
    assert!(drawn > 200, "only {drawn} pixels drawn");
    let (worst, over) = compare(&cpu, &gpu);
    assert!(worst <= 2, "off by {worst}, {over} over 1");
}

/// Filled shapes (a triangle, a self-overlapping star under non-zero winding,
/// a bezier blob under a clip): the GPU draws the CPU's pixels.
#[test]
fn fills_match_the_cpu() {
    use rusty_render::{Transform, vector};
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let fill = |lines, color| Item::Fill {
        lines: Arc::new(lines),
        color,
    };
    let star: Vec<(f32, f32)> = (0..5)
        .map(|i| {
            let a = (i * 2) as f32 * std::f32::consts::TAU / 5.0 - 1.57;
            (70.0 + 22.0 * a.cos(), 30.0 + 22.0 * a.sin())
        })
        .collect();
    let scene = Scene {
        items: vec![
            fill(vec![vec![(4.0, 4.0), (50.5, 12.0), (30.0, 40.0)]], 0xE6E8EC),
            fill(vec![star], 0x4F8CFF),
            Item::Clip(Some(Rect {
                x: 0.0,
                y: 30.0,
                w: 60.0,
                h: 34.0,
            })),
            fill(
                vector::path_lines("M2 20C10 2 22 38 30 20z", &Transform::translate(10.0, 36.0)),
                0xE5484D,
            ),
            Item::Clip(None),
        ],
    };
    let mut cpu = Pixmap::new(100, 64, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (100, 64), Some(BG))
        .expect("paint");
    let drawn = gpu.pixels().iter().filter(|&&p| p != BG).count();
    assert!(drawn > 500, "only {drawn} pixels drawn");
    let (worst, over) = compare(&cpu, &gpu);
    assert!(worst <= 2, "off by {worst}, {over} over 1");
}

/// The whole icon set of `rusty_ui` on one sheet, at two sizes: the GPU
/// draws the CPU's pixels (card #1891).
#[test]
fn the_icon_set_matches_the_cpu() {
    use rusty_ui::Icon;
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let items = Icon::ALL
        .iter()
        .enumerate()
        .flat_map(|(n, icon)| {
            let (col, row) = ((n % 7) as f32, (n / 7) as f32);
            [
                icon.stroke(6.0 + col * 40.0, 6.0 + row * 60.0, 16.0, 1.5, 0xE6E8EC),
                icon.stroke(6.0 + col * 40.0, 28.0 + row * 60.0, 28.0, 2.0, 0x4F8CFF),
            ]
        })
        .collect();
    let scene = Scene { items };
    let mut cpu = Pixmap::new(290, 190, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (290, 190), Some(BG))
        .expect("paint");
    let drawn = gpu.pixels().iter().filter(|&&p| p != BG).count();
    assert!(drawn > 2000, "only {drawn} pixels drawn");
    let (worst, over) = compare(&cpu, &gpu);
    assert!(worst <= 2, "off by {worst}, {over} over 1");
}
