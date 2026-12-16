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

#[test]
fn glass_on_the_gpu_matches_the_cpu_fallback() {
    use rusty_render::Material;
    let Some(mut g) = gpu() else { return };
    let mut ui = UiText::embedded().expect("fonts");
    let mut scene = board(320.0, 150.0, &ui);
    for (x, opacity) in [(20.0, 0.35), (170.0, 0.8)] {
        scene.items.push(Item::Glass {
            rect: Rect {
                x,
                y: 40.0,
                w: 130.0,
                h: 60.0,
            },
            radius: 10.0,
            material: Material {
                tint: 0x4F8CFF,
                opacity,
                rim: 0xFFFFFF,
                blur: 12.0,
                refraction: 8.0,
            },
        });
    }
    let mut cpu = Pixmap::new(320, 150, BG);
    scene.paint(&mut cpu, &mut ui);
    let gpu = g
        .paint(&scene, &mut ui, (320, 150), Some(BG))
        .expect("paint");
    let (worst, over) = compare(&cpu, &gpu);
    eprintln!("glass: worst {worst}, over 1: {over}");
    assert!(worst <= 2, "off by {worst}");
    assert!(over * 200 < 320 * 150, "{over} pixels off by more than 1");
}
